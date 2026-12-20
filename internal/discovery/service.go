package discovery

import (
	"context"
	"encoding/json"
	"fmt"
	"net"
	"os"
	"strconv"
	"sync"
	"time"

	"shareScreen/internal/protocol"

	"github.com/grandcat/zeroconf"
)

// Peer 局域网发现到的设备。
type Peer struct {
	DeviceID    string    `json:"deviceId"`
	Name        string    `json:"name"`
	Host        string    `json:"host"`
	Port        int       `json:"port"`
	Version     int       `json:"version"`
	Fingerprint string    `json:"fingerprint"`
	Source      string    `json:"source"`
	LastSeen    time.Time `json:"lastSeen"`
}

type broadcastPayload struct {
	DeviceID    string `json:"deviceId"`
	Name        string `json:"name"`
	Port        int    `json:"port"`
	Version     int    `json:"version"`
	Fingerprint string `json:"fingerprint"`
}

// Service 负责发布与浏览。
type Service struct {
	mu sync.RWMutex

	selfID   string
	selfName string
	selfFP   string
	port     int

	peers map[string]Peer // deviceId -> peer

	server   *zeroconf.Server
	udpConn  *net.UDPConn
	cancel   context.CancelFunc
	onChange func()
}

// New 创建发现服务。
func New(selfID, selfName, selfFP string, port int) *Service {
	return &Service{
		selfID:   selfID,
		selfName: selfName,
		selfFP:   selfFP,
		port:     port,
		peers:    map[string]Peer{},
	}
}

// SetOnChange 成员变化回调。
func (s *Service) SetOnChange(fn func()) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.onChange = fn
}

// Start 启动发布与浏览。
func (s *Service) Start(parent context.Context) error {
	ctx, cancel := context.WithCancel(parent)
	s.cancel = cancel

	if err := s.publish(); err != nil {
		// mDNS 失败不阻断，仍可走广播
		fmt.Fprintf(os.Stderr, "mDNS 发布失败: %v\n", err)
	}
	go s.browseMDNS(ctx)
	if err := s.startBroadcast(ctx); err != nil {
		fmt.Fprintf(os.Stderr, "UDP 广播启动失败: %v\n", err)
	}
	go s.expireLoop(ctx)
	return nil
}

// Stop 停止。
func (s *Service) Stop() {
	if s.cancel != nil {
		s.cancel()
		s.cancel = nil
	}
	if s.server != nil {
		s.server.Shutdown()
		s.server = nil
	}
	if s.udpConn != nil {
		_ = s.udpConn.Close()
		s.udpConn = nil
	}
}

func (s *Service) publish() error {
	meta := []string{
		"id=" + s.selfID,
		"name=" + s.selfName,
		"ver=" + strconv.Itoa(protocol.MajorVersion),
		"fp=" + s.selfFP,
	}
	instance := sanitizeInstance(s.selfName + "-" + s.selfID[:8])
	server, err := zeroconf.Register(instance, protocol.ServiceType, protocol.ServiceDomain, s.port, meta, nil)
	if err != nil {
		return err
	}
	s.server = server
	return nil
}

func sanitizeInstance(s string) string {
	out := make([]rune, 0, len(s))
	for _, r := range s {
		if r < 32 || r == '.' {
			continue
		}
		out = append(out, r)
		if len(out) >= 60 {
			break
		}
	}
	if len(out) == 0 {
		return "shareScreen"
	}
	return string(out)
}

func (s *Service) browseMDNS(ctx context.Context) {
	// grandcat/zeroconf@v1.0.0：Browse 异步启动 mainloop，上下文结束时会 close(entries)
	// 并 shutdown Resolver。不可复用同一 entries/Resolver，也不可在 Browse 返回后立刻 cancel。
	for {
		if err := s.browseMDNSOnce(ctx); err != nil {
			fmt.Fprintf(os.Stderr, "mDNS browse: %v\n", err)
		}
		select {
		case <-ctx.Done():
			return
		case <-time.After(2 * time.Second):
		}
	}
}

func (s *Service) browseMDNSOnce(ctx context.Context) error {
	resolver, err := zeroconf.NewResolver(nil)
	if err != nil {
		return err
	}
	entries := make(chan *zeroconf.ServiceEntry, 16)
	done := make(chan struct{})
	go func() {
		defer close(done)
		for e := range entries {
			s.ingestMDNS(e)
		}
	}()

	browseCtx, cancel := context.WithTimeout(ctx, 30*time.Second)
	defer cancel()

	if err := resolver.Browse(browseCtx, protocol.ServiceType, protocol.ServiceDomain, entries); err != nil {
		cancel()
		<-done
		return err
	}
	// 等浏览窗口结束；由库 close(entries)，再等消费协程退出。
	<-browseCtx.Done()
	<-done
	return nil
}

func (s *Service) ingestMDNS(e *zeroconf.ServiceEntry) {
	if e == nil {
		return
	}
	meta := map[string]string{}
	for _, t := range e.Text {
		if i := indexByte(t, '='); i > 0 {
			meta[t[:i]] = t[i+1:]
		}
	}
	id := meta["id"]
	if id == "" || id == s.selfID {
		return
	}
	host := ""
	if len(e.AddrIPv4) > 0 {
		host = e.AddrIPv4[0].String()
	} else if len(e.AddrIPv6) > 0 {
		host = e.AddrIPv6[0].String()
	}
	if host == "" {
		return
	}
	ver, _ := strconv.Atoi(meta["ver"])
	s.upsert(Peer{
		DeviceID:    id,
		Name:        meta["name"],
		Host:        host,
		Port:        e.Port,
		Version:     ver,
		Fingerprint: meta["fp"],
		Source:      "mdns",
		LastSeen:    time.Now(),
	})
}

func indexByte(s string, c byte) int {
	for i := 0; i < len(s); i++ {
		if s[i] == c {
			return i
		}
	}
	return -1
}

func (s *Service) startBroadcast(ctx context.Context) error {
	addr, err := net.ResolveUDPAddr("udp4", fmt.Sprintf(":%d", protocol.BroadcastPort))
	if err != nil {
		return err
	}
	conn, err := net.ListenUDP("udp4", addr)
	if err != nil {
		return err
	}
	s.udpConn = conn
	go s.readBroadcast(ctx, conn)
	go s.writeBroadcast(ctx)
	return nil
}

func (s *Service) writeBroadcast(ctx context.Context) {
	payload, _ := json.Marshal(broadcastPayload{
		DeviceID:    s.selfID,
		Name:        s.selfName,
		Port:        s.port,
		Version:     protocol.MajorVersion,
		Fingerprint: s.selfFP,
	})
	dst, err := net.ResolveUDPAddr("udp4", fmt.Sprintf("255.255.255.255:%d", protocol.BroadcastPort))
	if err != nil {
		return
	}
	ticker := time.NewTicker(3 * time.Second)
	defer ticker.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
			if s.udpConn != nil {
				_, _ = s.udpConn.WriteToUDP(payload, dst)
			}
		}
	}
}

func (s *Service) readBroadcast(ctx context.Context, conn *net.UDPConn) {
	buf := make([]byte, 2048)
	for {
		_ = conn.SetReadDeadline(time.Now().Add(2 * time.Second))
		n, addr, err := conn.ReadFromUDP(buf)
		if err != nil {
			select {
			case <-ctx.Done():
				return
			default:
				continue
			}
		}
		var p broadcastPayload
		if err := json.Unmarshal(buf[:n], &p); err != nil {
			continue
		}
		if p.DeviceID == "" || p.DeviceID == s.selfID {
			continue
		}
		host := addr.IP.String()
		s.upsert(Peer{
			DeviceID:    p.DeviceID,
			Name:        p.Name,
			Host:        host,
			Port:        p.Port,
			Version:     p.Version,
			Fingerprint: p.Fingerprint,
			Source:      "broadcast",
			LastSeen:    time.Now(),
		})
	}
}

func (s *Service) expireLoop(ctx context.Context) {
	ticker := time.NewTicker(5 * time.Second)
	defer ticker.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
			changed := false
			now := time.Now()
			s.mu.Lock()
			for id, p := range s.peers {
				if now.Sub(p.LastSeen) > 15*time.Second {
					delete(s.peers, id)
					changed = true
				}
			}
			cb := s.onChange
			s.mu.Unlock()
			if changed && cb != nil {
				cb()
			}
		}
	}
}

func (s *Service) upsert(p Peer) {
	if p.Name == "" {
		p.Name = p.DeviceID
	}
	s.mu.Lock()
	old, ok := s.peers[p.DeviceID]
	s.peers[p.DeviceID] = p
	cb := s.onChange
	s.mu.Unlock()
	if !ok || old.Host != p.Host || old.Port != p.Port || old.Name != p.Name {
		if cb != nil {
			cb()
		}
	}
}

// Peers 返回当前发现列表。
func (s *Service) Peers() []Peer {
	s.mu.RLock()
	defer s.mu.RUnlock()
	out := make([]Peer, 0, len(s.peers))
	for _, p := range s.peers {
		out = append(out, p)
	}
	return out
}
