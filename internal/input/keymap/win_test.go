package keymap

import "testing"

func TestWinVKRoundTripCommonKeys(t *testing.T) {
	cases := []struct {
		logic int
		vk    int
	}{
		{KeyA, 0x41},
		{KeyZ, 0x5A},
		{Key0, 0x30},
		{Key9, 0x39},
		{KeySpace, 0x20},
		{KeyReturn, 0x0D},
		{KeyEscape, 0x1B},
		{KeyLeft, 0x25},
		{KeyRight, 0x27},
		{KeyUp, 0x26},
		{KeyDown, 0x28},
		{KeyShift, 0x10},
		{KeyControl, 0x11},
		{KeyOption, 0x12}, // VK_MENU
		{KeyCommand, 0x5B}, // VK_LWIN
		{KeyF1, 0x70},
		{KeyF12, 0x7B},
	}
	for _, c := range cases {
		logic, ok := FromWinVK(c.vk)
		if !ok || logic != c.logic {
			t.Fatalf("FromWinVK(%#x)=%d,%v want %d", c.vk, logic, ok, c.logic)
		}
		vk, ok := ToWinVK(c.logic)
		if !ok || vk != c.vk {
			t.Fatalf("ToWinVK(%d)=%#x,%v want %#x", c.logic, vk, ok, c.vk)
		}
	}
}
