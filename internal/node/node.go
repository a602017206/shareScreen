package node

import (
	"context"
	"fmt"
	"net"
	"os"
	"path/filepath"
	"runtime"
	"sync"
	"time"

	"shareScreen/internal/cluster"
	"shareScreen/internal/discovery"
	"shareScreen/internal/focus"
	"shareScreen/internal/identity"
	"shareScreen/internal/input"
	"shareScreen/internal/layout"
	"shareScreen/internal/protocol"
	"shareScreen/internal/session"
)

// Node 聚合发现、会话、布局与输入。
type Node struct {
	mu sync.Mutex

	Identity  *identity.Store
	Cluster   *cluster.State
	Discovery *discovery.Service
	Sessions  *session.Manager
	Layout    *layout.Graph
	Focus     *focus.Machine
	Input     *input.Engine
	Port      int

	cancel   context.CancelFunc
	onChange func()
}

// DeviceView 前端设备视图。
type DeviceView struct {
	DeviceID    string `json:"deviceId"`
	Name        string `json:"name"`
	Host        string `json:"host"`
	Port        int    `json:"port"`
	OS          string `json:"os"`
	Online      bool   `json:"online"`
	Trusted     bool   `json:"trusted"`
	Connected   bool   `json:"connected"`
	Source      string `json:"source"`
	Fingerprint string `json:"fingerprint"`
	IsSelf      bool   `json:"isSelf"`
}

// StatusView 集群状态。
type StatusView struct {
	SelfID          string `json:"selfId"`
	SelfName        string `json:"selfName"`
	ControllerID    string `json:"controllerId"`
	Epoch           uint64 `json:"epoch"`
	FocusID         string `json:"focusId"`
	Port            int    `json:"port"`
	PairingCode     string `json:"pairingCode"`
	PairingActive   bool   `json:"pairingActive"`
	PairingExpiry   int64  `json:"pairingExpiry"`
	InputPermission string `json:"inputPermission"`
	InputEnabled    bool   `json:"inputEnabled"`
}

// Start 初始化并启动节点。
func Start(parent context.Context, onChange func()) (*Node, error) {
	host, _ := os.Hostname()
	if host == "" {
		host = "shareScreen"
	}
	dir, err := os.UserConfigDir()
	if err != nil {
		dir = "."
	}
	idDir := filepath.Join(dir, "shareScreen", "identity")
	idStore, err := identity.NewStore(idDir, host)
	if err != nil {
		return nil, err
	}

	port, err := pickPort(protocol.DefaultPort)
	if err != nil {
		return nil, err
	}

	st := cluster.New(idStore.ID(), idStore.Name(), runtime.GOOS, idStore.Fingerprint())
	disc := discovery.New(idStore.ID(), idStore.Name(), idStore.Fingerprint(), port)
	sess := session.NewManager(idStore, st, port)

	layoutPath := filepath.Join(dir, "shareScreen", "layout.json")
	g := layout.New(layoutPath)
	_ = g.Load()

	plat := input.NewPlatform()
	w, h := plat.ScreenSize()
	fm := focus.New(idStore.ID(), g, focus.Screen{Width: w, Height: h})

	n := &Node{
		Identity:  idStore,
		Cluster:   st,
		Discovery: disc,
		Sessions:  sess,
		Layout:    g,
		Focus:     fm,
		Port:      port,
		onChange:  onChange,
	}

	eng := input.NewEngine(
		idStore.ID(),
		plat,
		fm,
		func(deviceID string, ev protocol.InputEvent) error {
			if ev.Kind == protocol.InputFocusEnter {
				st.SetFocus(deviceID)
				if n.onChange != nil {
					n.onChange()
				}
			}
			if ev.Kind == protocol.InputFocusLeave {
				// 离开远程时焦点回本机在 Home 路径处理
			}
			return sess.SendInput(deviceID, ev)
		},
		func() bool { return st.IsController() },
		func() uint64 { return st.Epoch() },
	)
	n.Input = eng

	notify := func() {
		eng.SyncControllerRole()
		if n.onChange != nil {
			n.onChange()
		}
	}
	disc.SetOnChange(notify)
	sess.SetOnChange(notify)
	sess.SetOnInput(func(fromID string, ev protocol.InputEvent) {
		if ev.Kind == protocol.InputFocusEnter {
			st.SetFocus(idStore.ID())
		}
		eng.HandleRemote(fromID, ev)
		if n.onChange != nil {
			n.onChange()
		}
	})

	ctx, cancel := context.WithCancel(parent)
	n.cancel = cancel

	if err := sess.Start(ctx); err != nil {
		cancel()
		return nil, fmt.Errorf("启动会话监听失败: %w", err)
	}
	if err := disc.Start(ctx); err != nil {
		fmt.Fprintf(os.Stderr, "discovery: %v\n", err)
	}

	eng.SyncControllerRole()
	go n.autoConnectLoop(ctx)

	return n, nil
}

func pickPort(preferred int) (int, error) {
	for p := preferred; p < preferred+20; p++ {
		ln, err := net.Listen("tcp", fmt.Sprintf(":%d", p))
		if err == nil {
			_ = ln.Close()
			return p, nil
		}
	}
	return 0, fmt.Errorf("无法绑定端口")
}

// Stop 停止节点（可重复调用）。
func (n *Node) Stop() {
	if n == nil {
		return
	}
	if n.Input != nil {
		n.Input.StopCapture()
	}
	if n.cancel != nil {
		n.cancel()
		n.cancel = nil
	}
	if n.Discovery != nil {
		n.Discovery.Stop()
	}
	if n.Sessions != nil {
		n.Sessions.Stop()
	}
}

func (n *Node) autoConnectLoop(ctx context.Context) {
	ticker := time.NewTicker(5 * time.Second)
	defer ticker.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
			n.tryAutoConnect(ctx)
		}
	}
}

func (n *Node) tryAutoConnect(ctx context.Context) {
	connected := map[string]bool{}
	for _, id := range n.Sessions.ConnectedIDs() {
		connected[id] = true
	}
	for _, p := range n.Discovery.Peers() {
		if connected[p.DeviceID] {
			continue
		}
		if !n.Identity.IsTrusted(p.Fingerprint) {
			continue
		}
		_ = n.Sessions.Connect(ctx, p.Host, p.Port, "")
	}
}

// Status 返回状态视图。
func (n *Node) Status() StatusView {
	code, exp, active := n.Sessions.PairingStatus()
	var expUnix int64
	if active {
		expUnix = exp.Unix()
	}
	return StatusView{
		SelfID:          n.Identity.ID(),
		SelfName:        n.Identity.Name(),
		ControllerID:    n.Cluster.ControllerID(),
		Epoch:           n.Cluster.Epoch(),
		FocusID:         n.Focus.FocusID(),
		Port:            n.Port,
		PairingCode:     code,
		PairingActive:   active,
		PairingExpiry:   expUnix,
		InputPermission: n.Input.PermissionMessage(),
		InputEnabled:    n.Cluster.IsController() && n.Input.PermissionMessage() == "",
	}
}

// Devices 合并发现、信任与连接信息。
func (n *Node) Devices() []DeviceView {
	connected := map[string]bool{}
	for _, id := range n.Sessions.ConnectedIDs() {
		connected[id] = true
	}
	byID := map[string]DeviceView{}

	self := DeviceView{
		DeviceID:    n.Identity.ID(),
		Name:        n.Identity.Name(),
		OS:          runtime.GOOS,
		Online:      true,
		Trusted:     true,
		Connected:   true,
		Fingerprint: n.Identity.Fingerprint(),
		IsSelf:      true,
		Port:        n.Port,
		Source:      "self",
	}
	byID[self.DeviceID] = self

	for _, m := range n.Cluster.Members() {
		d := byID[m.DeviceID]
		d.DeviceID = m.DeviceID
		d.Name = m.Name
		d.OS = m.OS
		d.Online = m.Online || connected[m.DeviceID]
		d.Fingerprint = m.Fingerprint
		d.Trusted = n.Identity.IsTrusted(m.Fingerprint) || m.DeviceID == n.Identity.ID()
		d.Connected = connected[m.DeviceID] || m.DeviceID == n.Identity.ID()
		byID[m.DeviceID] = d
	}

	for _, p := range n.Discovery.Peers() {
		d := byID[p.DeviceID]
		d.DeviceID = p.DeviceID
		if d.Name == "" {
			d.Name = p.Name
		}
		d.Host = p.Host
		d.Port = p.Port
		d.Fingerprint = firstNonEmpty(d.Fingerprint, p.Fingerprint)
		d.Source = p.Source
		d.Trusted = n.Identity.IsTrusted(d.Fingerprint)
		d.Connected = connected[p.DeviceID]
		d.Online = true
		byID[p.DeviceID] = d
	}

	for _, t := range n.Identity.TrustedList() {
		d := byID[t.DeviceID]
		d.DeviceID = t.DeviceID
		if d.Name == "" {
			d.Name = t.Name
		}
		d.Fingerprint = t.Fingerprint
		d.Trusted = true
		d.Connected = connected[t.DeviceID]
		byID[t.DeviceID] = d
	}

	out := make([]DeviceView, 0, len(byID))
	for _, d := range byID {
		out = append(out, d)
	}
	return out
}

func firstNonEmpty(a, b string) string {
	if a != "" {
		return a
	}
	return b
}

// BeginPairing 开放配对。
func (n *Node) BeginPairing() (StatusView, error) {
	_, _, err := n.Sessions.BeginPairing()
	if err != nil {
		return StatusView{}, err
	}
	if n.onChange != nil {
		n.onChange()
	}
	return n.Status(), nil
}

// CancelPairing 取消配对。
func (n *Node) CancelPairing() StatusView {
	n.Sessions.CancelPairing()
	if n.onChange != nil {
		n.onChange()
	}
	return n.Status()
}

// PairWith 使用配对码连接发现到的设备。
func (n *Node) PairWith(deviceID, code string) error {
	var target *discovery.Peer
	for _, p := range n.Discovery.Peers() {
		if p.DeviceID == deviceID {
			cp := p
			target = &cp
			break
		}
	}
	if target == nil {
		return fmt.Errorf("未发现该设备，请确认双方在同一局域网")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	if err := n.Sessions.Connect(ctx, target.Host, target.Port, code); err != nil {
		return err
	}
	if n.onChange != nil {
		n.onChange()
	}
	return nil
}

// ConnectTrusted 连接已信任设备。
func (n *Node) ConnectTrusted(deviceID string) error {
	var target *discovery.Peer
	for _, p := range n.Discovery.Peers() {
		if p.DeviceID == deviceID {
			cp := p
			target = &cp
			break
		}
	}
	if target == nil {
		return fmt.Errorf("设备当前不在线或未被发现")
	}
	if !n.Identity.IsTrusted(target.Fingerprint) {
		return fmt.Errorf("设备尚未配对")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	return n.Sessions.Connect(ctx, target.Host, target.Port, "")
}

// GetLayout 返回布局快照。
func (n *Node) GetLayout() map[string]map[string]string {
	return n.Layout.Snapshot()
}

// SetLayoutNeighbor 设置邻接：side = left/right/up/down。
func (n *Node) SetLayoutNeighbor(neighborID, side string) error {
	if neighborID == "" || neighborID == n.Identity.ID() {
		return fmt.Errorf("无效邻居")
	}
	var s layout.Side
	switch side {
	case "left":
		s = layout.Left
	case "right":
		s = layout.Right
	case "up":
		s = layout.Up
	case "down":
		s = layout.Down
	default:
		return fmt.Errorf("无效方向")
	}
	n.Layout.SetNeighbor(n.Identity.ID(), s, neighborID)
	if err := n.Layout.Save(); err != nil {
		return err
	}
	if n.onChange != nil {
		n.onChange()
	}
	return nil
}

// ClearLayout 清空布局。
func (n *Node) ClearLayout() error {
	for id := range n.Layout.Snapshot() {
		n.Layout.ClearDevice(id)
	}
	if err := n.Layout.Save(); err != nil {
		return err
	}
	if n.onChange != nil {
		n.onChange()
	}
	return nil
}

// EnableInputCapture 尝试启用捕获（需主控 + 权限）。
func (n *Node) EnableInputCapture() error {
	n.Input.SyncControllerRole()
	if msg := n.Input.PermissionMessage(); msg != "" {
		n.Input.PromptPermission()
		return fmt.Errorf("%s", msg)
	}
	return n.Input.StartCapture()
}
