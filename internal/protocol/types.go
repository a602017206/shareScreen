package protocol

import "encoding/json"

const (
	MajorVersion = 1
	ServiceType  = "_sharescreen._tcp"
	ServiceDomain = "local."
	DefaultPort  = 17890
	BroadcastPort = 17891
)

// Stream 用途（yamux 流首字节）。
const (
	StreamControl byte = 1
	StreamInput   byte = 2
	StreamFile    byte = 3
)

// 控制面消息类型。
const (
	TypeHello         = "hello"
	TypePairRequest   = "pair_request"
	TypePairResponse  = "pair_response"
	TypeClusterSync   = "cluster_sync"
	TypeHeartbeat     = "heartbeat"
	TypeHeartbeatAck  = "heartbeat_ack"
)

// Envelope 控制面信封。
type Envelope struct {
	Type    string          `json:"type"`
	Payload json.RawMessage `json:"payload"`
}

// Hello 连接后首包。
type Hello struct {
	DeviceID    string `json:"deviceId"`
	Name        string `json:"name"`
	OS          string `json:"os"`
	Version     int    `json:"version"`
	Fingerprint string `json:"fingerprint"`
	Port        int    `json:"port"`
}

// PairRequest 配对请求。
type PairRequest struct {
	Code        string `json:"code"`
	DeviceID    string `json:"deviceId"`
	Name        string `json:"name"`
	Fingerprint string `json:"fingerprint"`
}

// PairResponse 配对结果。
type PairResponse struct {
	OK      bool   `json:"ok"`
	Message string `json:"message"`
}

// Member 集群成员快照。
type Member struct {
	DeviceID    string `json:"deviceId"`
	Name        string `json:"name"`
	OS          string `json:"os"`
	Online      bool   `json:"online"`
	Fingerprint string `json:"fingerprint"`
}

// ClusterSync 集群状态同步。
type ClusterSync struct {
	ControllerID string   `json:"controllerId"`
	Epoch        uint64   `json:"epoch"`
	FocusID      string   `json:"focusId"`
	Members      []Member `json:"members"`
}

// Heartbeat 心跳。
type Heartbeat struct {
	Ts int64 `json:"ts"`
}
