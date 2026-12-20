package session

import (
	"context"
	"crypto/rand"
	"crypto/tls"
	"encoding/pem"
	"fmt"
	"io"
	"net"
	"runtime"
	"sync"
	"time"

	"shareScreen/internal/cluster"
	"shareScreen/internal/identity"
	"shareScreen/internal/protocol"

	"github.com/hashicorp/yamux"
)

// PeerSession 与单个对端的会话。
type PeerSession struct {
	DeviceID    string
	Name        string
	Fingerprint string
	conn        *tls.Conn
	yamux       *yamux.Session
	control     net.Conn

	inputMu sync.Mutex
	input   net.Conn
}

// Manager 管理监听、配对与已连接会话。
type Manager struct {
	mu sync.RWMutex

	identity *identity.Store
	cluster  *cluster.State
	port     int

	listener net.Listener
	cancel   context.CancelFunc

	sessions map[string]*PeerSession

	pairingCode   string
	pairingExpiry time.Time

	onChange      func()
	onInput       func(fromID string, ev protocol.InputEvent)
	onConnected   func(deviceID string)
}

// NewManager 创建会话管理器。
func NewManager(idStore *identity.Store, st *cluster.State, port int) *Manager {
	return &Manager{
		identity: idStore,
		cluster:  st,
		port:     port,
		sessions: map[string]*PeerSession{},
	}
}

// SetOnChange 状态变化回调。
func (m *Manager) SetOnChange(fn func()) {
	m.mu.Lock()
	m.onChange = fn
	m.mu.Unlock()
}

// SetOnInput 输入事件回调。
func (m *Manager) SetOnInput(fn func(fromID string, ev protocol.InputEvent)) {
	m.mu.Lock()
	m.onInput = fn
	m.mu.Unlock()
}

// SetOnConnected 新会话建立回调。
func (m *Manager) SetOnConnected(fn func(deviceID string)) {
	m.mu.Lock()
	m.onConnected = fn
	m.mu.Unlock()
}

func (m *Manager) notify() {
	m.mu.RLock()
	cb := m.onChange
	m.mu.RUnlock()
	if cb != nil {
		cb()
	}
}

// Start 开始 TLS 监听。
func (m *Manager) Start(parent context.Context) error {
	ctx, cancel := context.WithCancel(parent)
	m.cancel = cancel

	ln, err := tls.Listen("tcp", fmt.Sprintf(":%d", m.port), m.identity.TLSConfigServer())
	if err != nil {
		return err
	}
	m.listener = ln
	go m.acceptLoop(ctx)
	return nil
}

// Stop 停止。
func (m *Manager) Stop() {
	if m.cancel != nil {
		m.cancel()
	}
	if m.listener != nil {
		_ = m.listener.Close()
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	for id, s := range m.sessions {
		m.closeSessionLocked(s)
		delete(m.sessions, id)
	}
}

func (m *Manager) acceptLoop(ctx context.Context) {
	for {
		conn, err := m.listener.Accept()
		if err != nil {
			select {
			case <-ctx.Done():
				return
			default:
				time.Sleep(100 * time.Millisecond)
				continue
			}
		}
		tlsConn, ok := conn.(*tls.Conn)
		if !ok {
			_ = conn.Close()
			continue
		}
		go m.handleIncoming(ctx, tlsConn)
	}
}

func (m *Manager) handleIncoming(ctx context.Context, conn *tls.Conn) {
	_ = conn.SetDeadline(time.Now().Add(15 * time.Second))
	if err := conn.Handshake(); err != nil {
		_ = conn.Close()
		return
	}
	_ = conn.SetDeadline(time.Time{})

	ym, err := yamux.Server(conn, yamux.DefaultConfig())
	if err != nil {
		_ = conn.Close()
		return
	}
	stream, err := ym.Accept()
	if err != nil {
		_ = ym.Close()
		return
	}
	if err := readStreamType(stream, protocol.StreamControl); err != nil {
		_ = ym.Close()
		return
	}
	ps, err := m.handshake(stream, conn, ym)
	if err != nil {
		_ = ym.Close()
		return
	}
	go m.acceptExtraStreams(ctx, ps)
	go m.serveControl(ctx, ps)
}

// Connect 主动连接对端；pairCode 非空则发起配对。
func (m *Manager) Connect(ctx context.Context, host string, port int, pairCode string) error {
	addr := fmt.Sprintf("%s:%d", host, port)
	dialer := &net.Dialer{Timeout: 8 * time.Second}
	raw, err := tls.DialWithDialer(dialer, "tcp", addr, m.identity.TLSConfigClient())
	if err != nil {
		return err
	}
	ym, err := yamux.Client(raw, yamux.DefaultConfig())
	if err != nil {
		_ = raw.Close()
		return err
	}
	stream, err := ym.Open()
	if err != nil {
		_ = ym.Close()
		return err
	}
	if _, err := stream.Write([]byte{protocol.StreamControl}); err != nil {
		_ = ym.Close()
		return err
	}
	ps, err := m.handshake(stream, raw, ym)
	if err != nil {
		_ = ym.Close()
		return err
	}
	if pairCode != "" {
		if err := m.sendPair(ps, pairCode); err != nil {
			m.removeSession(ps.DeviceID)
			return err
		}
	} else if !m.identity.IsTrusted(ps.Fingerprint) {
		m.removeSession(ps.DeviceID)
		return fmt.Errorf("尚未信任该设备，请先完成配对")
	}
	go m.acceptExtraStreams(ctx, ps)
	go m.serveControl(ctx, ps)
	_ = m.sendClusterSync(ps)
	return nil
}

func readStreamType(r io.Reader, expect byte) error {
	var b [1]byte
	if _, err := io.ReadFull(r, b[:]); err != nil {
		return err
	}
	if b[0] != expect {
		return fmt.Errorf("意外流类型 %d", b[0])
	}
	return nil
}

func (m *Manager) handshake(control net.Conn, conn *tls.Conn, ym *yamux.Session) (*PeerSession, error) {
	hello := protocol.Hello{
		DeviceID:    m.identity.ID(),
		Name:        m.identity.Name(),
		OS:          runtime.GOOS,
		Version:     protocol.MajorVersion,
		Fingerprint: m.identity.Fingerprint(),
		Port:        m.port,
	}
	if err := protocol.WriteFrame(control, protocol.TypeHello, hello); err != nil {
		return nil, err
	}
	env, err := protocol.ReadFrame(control)
	if err != nil {
		return nil, err
	}
	if env.Type != protocol.TypeHello {
		return nil, fmt.Errorf("期望 hello，收到 %s", env.Type)
	}
	var peerHello protocol.Hello
	if err := protocol.DecodePayload(env, &peerHello); err != nil {
		return nil, err
	}
	if peerHello.Version != protocol.MajorVersion {
		return nil, fmt.Errorf("协议版本不兼容")
	}
	state := conn.ConnectionState()
	if len(state.PeerCertificates) == 0 {
		return nil, fmt.Errorf("缺少对端证书")
	}
	fp := identity.FingerprintFromTLS(state.PeerCertificates[0])
	if peerHello.Fingerprint != "" && peerHello.Fingerprint != fp {
		return nil, fmt.Errorf("指纹不一致")
	}

	ps := &PeerSession{
		DeviceID:    peerHello.DeviceID,
		Name:        peerHello.Name,
		Fingerprint: fp,
		conn:        conn,
		yamux:       ym,
		control:     control,
	}
	m.mu.Lock()
	if old, ok := m.sessions[ps.DeviceID]; ok {
		m.closeSessionLocked(old)
	}
	m.sessions[ps.DeviceID] = ps
	m.mu.Unlock()

	m.cluster.UpsertMember(protocol.Member{
		DeviceID:    ps.DeviceID,
		Name:        ps.Name,
		OS:          peerHello.OS,
		Online:      true,
		Fingerprint: fp,
	})
	m.notify()
	return ps, nil
}

func (m *Manager) sendPair(ps *PeerSession, code string) error {
	req := protocol.PairRequest{
		Code:        code,
		DeviceID:    m.identity.ID(),
		Name:        m.identity.Name(),
		Fingerprint: m.identity.Fingerprint(),
	}
	if err := protocol.WriteFrame(ps.control, protocol.TypePairRequest, req); err != nil {
		return err
	}
	deadline := time.Now().Add(15 * time.Second)
	for time.Now().Before(deadline) {
		_ = ps.control.SetReadDeadline(time.Now().Add(5 * time.Second))
		env, err := protocol.ReadFrame(ps.control)
		_ = ps.control.SetReadDeadline(time.Time{})
		if err != nil {
			return err
		}
		if env.Type != protocol.TypePairResponse {
			continue
		}
		var resp protocol.PairResponse
		if err := protocol.DecodePayload(env, &resp); err != nil {
			return err
		}
		if !resp.OK {
			return fmt.Errorf("配对失败: %s", resp.Message)
		}
		return m.identity.Trust(identity.TrustedPeer{
			DeviceID:    ps.DeviceID,
			Name:        ps.Name,
			Fingerprint: ps.Fingerprint,
			CertPEM:     string(certPEMFromConn(ps.conn)),
		})
	}
	return fmt.Errorf("等待配对响应超时")
}

func certPEMFromConn(conn *tls.Conn) []byte {
	state := conn.ConnectionState()
	if len(state.PeerCertificates) == 0 {
		return nil
	}
	return pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: state.PeerCertificates[0].Raw})
}

func (m *Manager) serveControl(ctx context.Context, ps *PeerSession) {
	defer func() {
		m.removeSession(ps.DeviceID)
		m.cluster.SetOnline(ps.DeviceID, false)
		m.notify()
	}()

	if m.identity.IsTrusted(ps.Fingerprint) {
		_ = m.sendClusterSync(ps)
	}
	ticker := time.NewTicker(2 * time.Second)
	defer ticker.Stop()

	type result struct {
		env protocol.Envelope
		err error
	}
	ch := make(chan result, 1)
	go func() {
		for {
			env, err := protocol.ReadFrame(ps.control)
			ch <- result{env, err}
			if err != nil {
				return
			}
		}
	}()

	for {
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
			if m.identity.IsTrusted(ps.Fingerprint) {
				_ = protocol.WriteFrame(ps.control, protocol.TypeHeartbeat, protocol.Heartbeat{Ts: time.Now().Unix()})
			}
		case r := <-ch:
			if r.err != nil {
				return
			}
			if err := m.handleControl(ps, r.env); err != nil {
				return
			}
		}
	}
}

func (m *Manager) handleControl(ps *PeerSession, env protocol.Envelope) error {
	switch env.Type {
	case protocol.TypePairRequest:
		var req protocol.PairRequest
		if err := protocol.DecodePayload(env, &req); err != nil {
			return err
		}
		resp := m.evaluatePair(ps, req)
		_ = protocol.WriteFrame(ps.control, protocol.TypePairResponse, resp)
		if resp.OK {
			_ = m.identity.Trust(identity.TrustedPeer{
				DeviceID:    ps.DeviceID,
				Name:        ps.Name,
				Fingerprint: ps.Fingerprint,
				CertPEM:     string(certPEMFromConn(ps.conn)),
			})
			_ = m.sendClusterSync(ps)
			m.notify()
		}
	case protocol.TypeClusterSync:
		var sync protocol.ClusterSync
		if err := protocol.DecodePayload(env, &sync); err != nil {
			return err
		}
		m.cluster.ApplyRemote(sync)
		m.notify()
	case protocol.TypeHeartbeat:
		_ = protocol.WriteFrame(ps.control, protocol.TypeHeartbeatAck, protocol.Heartbeat{Ts: time.Now().Unix()})
	case protocol.TypeHeartbeatAck:
		// ignore
	case protocol.TypeHello:
		// ignore late
	default:
		// ignore unknown for forward compat
	}
	return nil
}

func (m *Manager) evaluatePair(ps *PeerSession, req protocol.PairRequest) protocol.PairResponse {
	m.mu.RLock()
	code := m.pairingCode
	exp := m.pairingExpiry
	m.mu.RUnlock()
	if code == "" || time.Now().After(exp) {
		return protocol.PairResponse{OK: false, Message: "当前未开放配对或已过期"}
	}
	if req.Code != code {
		return protocol.PairResponse{OK: false, Message: "配对码错误"}
	}
	if ps.Fingerprint == "" {
		return protocol.PairResponse{OK: false, Message: "无效证书"}
	}
	return protocol.PairResponse{OK: true, Message: "配对成功"}
}

func (m *Manager) sendClusterSync(ps *PeerSession) error {
	return protocol.WriteFrame(ps.control, protocol.TypeClusterSync, m.cluster.Snapshot())
}

// BeginPairing 生成本机配对码，有效期 60 秒。
func (m *Manager) BeginPairing() (string, time.Time, error) {
	code, err := randomDigits(6)
	if err != nil {
		return "", time.Time{}, err
	}
	exp := time.Now().Add(60 * time.Second)
	m.mu.Lock()
	m.pairingCode = code
	m.pairingExpiry = exp
	m.mu.Unlock()
	return code, exp, nil
}

// CancelPairing 取消配对窗口。
func (m *Manager) CancelPairing() {
	m.mu.Lock()
	m.pairingCode = ""
	m.pairingExpiry = time.Time{}
	m.mu.Unlock()
}

// PairingStatus 当前配对窗口。
func (m *Manager) PairingStatus() (code string, expiry time.Time, active bool) {
	m.mu.RLock()
	defer m.mu.RUnlock()
	if m.pairingCode == "" || time.Now().After(m.pairingExpiry) {
		return "", time.Time{}, false
	}
	return m.pairingCode, m.pairingExpiry, true
}

// ConnectedIDs 已连接设备。
func (m *Manager) ConnectedIDs() []string {
	m.mu.RLock()
	defer m.mu.RUnlock()
	out := make([]string, 0, len(m.sessions))
	for id := range m.sessions {
		out = append(out, id)
	}
	return out
}

func (m *Manager) removeSession(id string) {
	m.mu.Lock()
	defer m.mu.Unlock()
	if s, ok := m.sessions[id]; ok {
		m.closeSessionLocked(s)
		delete(m.sessions, id)
	}
}

func (m *Manager) closeSessionLocked(s *PeerSession) {
	s.inputMu.Lock()
	if s.input != nil {
		_ = s.input.Close()
		s.input = nil
	}
	s.inputMu.Unlock()
	if s.control != nil {
		_ = s.control.Close()
	}
	if s.yamux != nil {
		_ = s.yamux.Close()
	}
	if s.conn != nil {
		_ = s.conn.Close()
	}
}

func (m *Manager) acceptExtraStreams(ctx context.Context, ps *PeerSession) {
	for {
		stream, err := ps.yamux.Accept()
		if err != nil {
			return
		}
		var b [1]byte
		if _, err := io.ReadFull(stream, b[:]); err != nil {
			_ = stream.Close()
			continue
		}
		switch b[0] {
		case protocol.StreamInput:
			go m.readInputStream(ctx, ps, stream)
		case protocol.StreamFile:
			_ = stream.Close() // M5
		default:
			_ = stream.Close()
		}
	}
}

func (m *Manager) readInputStream(ctx context.Context, ps *PeerSession, stream net.Conn) {
	defer stream.Close()
	for {
		select {
		case <-ctx.Done():
			return
		default:
		}
		env, err := protocol.ReadFrame(stream)
		if err != nil {
			return
		}
		if env.Type != protocol.TypeInputEvent {
			continue
		}
		var ev protocol.InputEvent
		if err := protocol.DecodePayload(env, &ev); err != nil {
			continue
		}
		m.mu.RLock()
		cb := m.onInput
		m.mu.RUnlock()
		if cb != nil {
			cb(ps.DeviceID, ev)
		}
	}
}

// SendInput 向指定设备发送输入事件。
func (m *Manager) SendInput(deviceID string, ev protocol.InputEvent) error {
	m.mu.RLock()
	ps := m.sessions[deviceID]
	m.mu.RUnlock()
	if ps == nil {
		return fmt.Errorf("设备未连接")
	}
	stream, err := m.ensureInputStream(ps)
	if err != nil {
		return err
	}
	ps.inputMu.Lock()
	defer ps.inputMu.Unlock()
	return protocol.WriteFrame(stream, protocol.TypeInputEvent, ev)
}

func (m *Manager) ensureInputStream(ps *PeerSession) (net.Conn, error) {
	ps.inputMu.Lock()
	defer ps.inputMu.Unlock()
	if ps.input != nil {
		return ps.input, nil
	}
	stream, err := ps.yamux.Open()
	if err != nil {
		return nil, err
	}
	if _, err := stream.Write([]byte{protocol.StreamInput}); err != nil {
		_ = stream.Close()
		return nil, err
	}
	ps.input = stream
	return stream, nil
}

func randomDigits(n int) (string, error) {
	const digits = "0123456789"
	b := make([]byte, n)
	if _, err := rand.Read(b); err != nil {
		return "", err
	}
	for i := range b {
		b[i] = digits[int(b[i])%10]
	}
	return string(b), nil
}
