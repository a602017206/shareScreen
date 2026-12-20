package cluster

import (
	"sync"

	"shareScreen/internal/protocol"
)

// State 集群权威状态（本机视角）。
type State struct {
	mu sync.RWMutex

	selfID       string
	controllerID string
	epoch        uint64
	focusID      string
	members      map[string]protocol.Member
}

// New 创建状态；启动者为本机 Controller。
func New(selfID, selfName, selfOS, selfFP string) *State {
	s := &State{
		selfID:       selfID,
		controllerID: selfID,
		epoch:        1,
		focusID:      selfID,
		members:      map[string]protocol.Member{},
	}
	s.members[selfID] = protocol.Member{
		DeviceID:    selfID,
		Name:        selfName,
		OS:          selfOS,
		Online:      true,
		Fingerprint: selfFP,
	}
	return s
}

// Snapshot 导出同步包。
func (s *State) Snapshot() protocol.ClusterSync {
	s.mu.RLock()
	defer s.mu.RUnlock()
	members := make([]protocol.Member, 0, len(s.members))
	for _, m := range s.members {
		members = append(members, m)
	}
	return protocol.ClusterSync{
		ControllerID: s.controllerID,
		Epoch:        s.epoch,
		FocusID:      s.focusID,
		Members:      members,
	}
}

// ApplyRemote 合并对端同步（epoch 更大则接受主控）。
func (s *State) ApplyRemote(sync protocol.ClusterSync) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if sync.Epoch > s.epoch {
		s.epoch = sync.Epoch
		s.controllerID = sync.ControllerID
		if sync.FocusID != "" {
			s.focusID = sync.FocusID
		}
	}
	for _, m := range sync.Members {
		cur, ok := s.members[m.DeviceID]
		if !ok {
			s.members[m.DeviceID] = m
			continue
		}
		cur.Name = m.Name
		cur.OS = m.OS
		cur.Fingerprint = m.Fingerprint
		if m.Online {
			cur.Online = true
		}
		s.members[m.DeviceID] = cur
	}
}

// UpsertMember 更新成员。
func (s *State) UpsertMember(m protocol.Member) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.members[m.DeviceID] = m
}

// SetOnline 设置在线状态。
func (s *State) SetOnline(deviceID string, online bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if m, ok := s.members[deviceID]; ok {
		m.Online = online
		s.members[deviceID] = m
	}
	if !online && s.focusID == deviceID {
		s.focusID = s.selfID
	}
	if !online && s.controllerID == deviceID {
		// 简单回落：本机接管并升 epoch
		s.controllerID = s.selfID
		s.epoch++
		s.focusID = s.selfID
	}
}

// ControllerID / Epoch / FocusID 访问。
func (s *State) ControllerID() string {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.controllerID
}

func (s *State) Epoch() uint64 {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.epoch
}

func (s *State) FocusID() string {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.focusID
}

// SetFocus 更新焦点。
func (s *State) SetFocus(id string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if id != "" {
		s.focusID = id
	}
}

// IsController 本机是否为 Controller。
func (s *State) IsController() bool {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.controllerID == s.selfID
}

// Members 列表。
func (s *State) Members() []protocol.Member {
	s.mu.RLock()
	defer s.mu.RUnlock()
	out := make([]protocol.Member, 0, len(s.members))
	for _, m := range s.members {
		out = append(out, m)
	}
	return out
}
