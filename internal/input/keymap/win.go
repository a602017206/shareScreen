package keymap

// Windows 虚拟键码 (VK_*) ↔ 逻辑键码。

var winToLogic = map[int]int{
	0x41: KeyA, 0x42: KeyB, 0x43: KeyC, 0x44: KeyD, 0x45: KeyE,
	0x46: KeyF, 0x47: KeyG, 0x48: KeyH, 0x49: KeyI, 0x4A: KeyJ,
	0x4B: KeyK, 0x4C: KeyL, 0x4D: KeyM, 0x4E: KeyN, 0x4F: KeyO,
	0x50: KeyP, 0x51: KeyQ, 0x52: KeyR, 0x53: KeyS, 0x54: KeyT,
	0x55: KeyU, 0x56: KeyV, 0x57: KeyW, 0x58: KeyX, 0x59: KeyY,
	0x5A: KeyZ,
	0x30: Key0, 0x31: Key1, 0x32: Key2, 0x33: Key3, 0x34: Key4,
	0x35: Key5, 0x36: Key6, 0x37: Key7, 0x38: Key8, 0x39: Key9,
	0x20: KeySpace, 0x0D: KeyReturn, 0x09: KeyTab, 0x1B: KeyEscape,
	0x08: KeyBackspace, 0x2E: KeyDelete,
	0x25: KeyLeft, 0x27: KeyRight, 0x26: KeyUp, 0x28: KeyDown,
	0x10: KeyShift, 0xA0: KeyShift, 0xA1: KeyShift, // SHIFT / L / R
	0x11: KeyControl, 0xA2: KeyControl, 0xA3: KeyControl,
	0x12: KeyOption, 0xA4: KeyOption, 0xA5: KeyOption, // MENU / LALT / RALT
	0x5B: KeyCommand, 0x5C: KeyCommand, // LWIN / RWIN
	0x70: KeyF1, 0x71: KeyF2, 0x72: KeyF3, 0x73: KeyF4,
	0x74: KeyF5, 0x75: KeyF6, 0x76: KeyF7, 0x77: KeyF8,
	0x78: KeyF9, 0x79: KeyF10, 0x7A: KeyF11, 0x7B: KeyF12,
}

var logicToWin map[int]int

func init() {
	logicToWin = map[int]int{}
	for vk, logic := range winToLogic {
		if prev, ok := logicToWin[logic]; !ok || vk < prev {
			logicToWin[logic] = vk
		}
	}
}

// FromWinVK 将 Windows 虚拟键码转为逻辑键码。
func FromWinVK(vk int) (int, bool) {
	v, ok := winToLogic[vk]
	return v, ok
}

// ToWinVK 将逻辑键码转为 Windows 虚拟键码。
func ToWinVK(logic int) (int, bool) {
	v, ok := logicToWin[logic]
	return v, ok
}
