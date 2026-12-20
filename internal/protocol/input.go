package protocol

// 输入相关消息类型。
const (
	TypeInputEvent = "input_event"
)

// InputKind 逻辑输入事件类型。
const (
	InputMoveRel    = "move_rel"
	InputMoveAbs    = "move_abs"
	InputButton     = "button"
	InputWheel      = "wheel"
	InputKey        = "key"
	InputFocusEnter = "focus_enter"
	InputFocusLeave = "focus_leave"
)

// InputEvent 跨机输入事件（控制面/输入流共用 JSON 帧）。
type InputEvent struct {
	Kind   string  `json:"kind"`
	DX     float64 `json:"dx,omitempty"`
	DY     float64 `json:"dy,omitempty"`
	X      float64 `json:"x,omitempty"` // 0~1 归一化或像素，由 AbsMode 区分
	Y      float64 `json:"y,omitempty"`
	AbsNorm bool   `json:"absNorm,omitempty"` // true 表示 X/Y 为 0~1
	Button int     `json:"button,omitempty"`  // 1左 2右 3中
	Down   bool    `json:"down,omitempty"`
	WheelX float64 `json:"wheelX,omitempty"`
	WheelY float64 `json:"wheelY,omitempty"`
	KeyCode int    `json:"keyCode,omitempty"` // 逻辑键码
	Modifiers int  `json:"modifiers,omitempty"`
	Epoch  uint64  `json:"epoch,omitempty"`
}
