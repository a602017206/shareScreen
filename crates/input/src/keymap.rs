//! 跨平台逻辑键码与 OS 原生虚拟键码双向映射表（支持 macOS CGKeyCode 与 Windows VK）。

use sharescreen_proto::input::LogicalKey;

/// macOS ANSI CGKeyCode 与 [`LogicalKey`] 映射表。
const MAC_KEYMAP: &[(u16, LogicalKey)] = &[
    (0, LogicalKey::A),
    (11, LogicalKey::B),
    (8, LogicalKey::C),
    (2, LogicalKey::D),
    (14, LogicalKey::E),
    (3, LogicalKey::F),
    (5, LogicalKey::G),
    (4, LogicalKey::H),
    (34, LogicalKey::I),
    (38, LogicalKey::J),
    (40, LogicalKey::K),
    (37, LogicalKey::L),
    (46, LogicalKey::M),
    (45, LogicalKey::N),
    (31, LogicalKey::O),
    (35, LogicalKey::P),
    (12, LogicalKey::Q),
    (15, LogicalKey::R),
    (1, LogicalKey::S),
    (17, LogicalKey::T),
    (32, LogicalKey::U),
    (9, LogicalKey::V),
    (13, LogicalKey::W),
    (7, LogicalKey::X),
    (16, LogicalKey::Y),
    (6, LogicalKey::Z),
    (29, LogicalKey::Num0),
    (18, LogicalKey::Num1),
    (19, LogicalKey::Num2),
    (20, LogicalKey::Num3),
    (21, LogicalKey::Num4),
    (23, LogicalKey::Num5),
    (22, LogicalKey::Num6),
    (26, LogicalKey::Num7),
    (28, LogicalKey::Num8),
    (25, LogicalKey::Num9),
    (49, LogicalKey::Space),
    (36, LogicalKey::Return),
    (48, LogicalKey::Tab),
    (53, LogicalKey::Escape),
    (51, LogicalKey::Backspace),
    (117, LogicalKey::Delete),
    (115, LogicalKey::Home),
    (119, LogicalKey::End),
    (116, LogicalKey::PageUp),
    (121, LogicalKey::PageDown),
    (123, LogicalKey::Left),
    (124, LogicalKey::Right),
    (126, LogicalKey::Up),
    (125, LogicalKey::Down),
    (56, LogicalKey::Shift),
    (59, LogicalKey::Control),
    (58, LogicalKey::Option),
    (55, LogicalKey::Command),
    (57, LogicalKey::CapsLock),
    (122, LogicalKey::F1),
    (120, LogicalKey::F2),
    (99, LogicalKey::F3),
    (118, LogicalKey::F4),
    (96, LogicalKey::F5),
    (97, LogicalKey::F6),
    (98, LogicalKey::F7),
    (100, LogicalKey::F8),
    (101, LogicalKey::F9),
    (109, LogicalKey::F10),
    (103, LogicalKey::F11),
    (111, LogicalKey::F12),
    (27, LogicalKey::Minus),
    (24, LogicalKey::Equal),
    (33, LogicalKey::LeftBracket),
    (30, LogicalKey::RightBracket),
    (42, LogicalKey::Backslash),
    (41, LogicalKey::Semicolon),
    (39, LogicalKey::Quote),
    (50, LogicalKey::Grave),
    (43, LogicalKey::Comma),
    (47, LogicalKey::Period),
    (44, LogicalKey::Slash),
];

/// Windows 虚拟键码（VK）与 [`LogicalKey`] 映射表。
const WIN_KEYMAP: &[(u16, LogicalKey)] = &[
    (0x41, LogicalKey::A),
    (0x42, LogicalKey::B),
    (0x43, LogicalKey::C),
    (0x44, LogicalKey::D),
    (0x45, LogicalKey::E),
    (0x46, LogicalKey::F),
    (0x47, LogicalKey::G),
    (0x48, LogicalKey::H),
    (0x49, LogicalKey::I),
    (0x4A, LogicalKey::J),
    (0x4B, LogicalKey::K),
    (0x4C, LogicalKey::L),
    (0x4D, LogicalKey::M),
    (0x4E, LogicalKey::N),
    (0x4F, LogicalKey::O),
    (0x50, LogicalKey::P),
    (0x51, LogicalKey::Q),
    (0x52, LogicalKey::R),
    (0x53, LogicalKey::S),
    (0x54, LogicalKey::T),
    (0x55, LogicalKey::U),
    (0x56, LogicalKey::V),
    (0x57, LogicalKey::W),
    (0x58, LogicalKey::X),
    (0x59, LogicalKey::Y),
    (0x5A, LogicalKey::Z),
    (0x30, LogicalKey::Num0),
    (0x31, LogicalKey::Num1),
    (0x32, LogicalKey::Num2),
    (0x33, LogicalKey::Num3),
    (0x34, LogicalKey::Num4),
    (0x35, LogicalKey::Num5),
    (0x36, LogicalKey::Num6),
    (0x37, LogicalKey::Num7),
    (0x38, LogicalKey::Num8),
    (0x39, LogicalKey::Num9),
    (0x20, LogicalKey::Space),
    (0x0D, LogicalKey::Return),
    (0x09, LogicalKey::Tab),
    (0x1B, LogicalKey::Escape),
    (0x08, LogicalKey::Backspace),
    (0x2E, LogicalKey::Delete),
    (0x2D, LogicalKey::Insert),
    (0x24, LogicalKey::Home),
    (0x23, LogicalKey::End),
    (0x21, LogicalKey::PageUp),
    (0x22, LogicalKey::PageDown),
    (0x25, LogicalKey::Left),
    (0x27, LogicalKey::Right),
    (0x26, LogicalKey::Up),
    (0x28, LogicalKey::Down),
    (0xA0, LogicalKey::Shift),   // VK_LSHIFT
    (0xA2, LogicalKey::Control), // VK_LCONTROL
    (0xA4, LogicalKey::Option),  // VK_LMENU (Alt)
    (0x5B, LogicalKey::Command), // VK_LWIN
    (0x14, LogicalKey::CapsLock),
    (0x70, LogicalKey::F1),
    (0x71, LogicalKey::F2),
    (0x72, LogicalKey::F3),
    (0x73, LogicalKey::F4),
    (0x74, LogicalKey::F5),
    (0x75, LogicalKey::F6),
    (0x76, LogicalKey::F7),
    (0x77, LogicalKey::F8),
    (0x78, LogicalKey::F9),
    (0x79, LogicalKey::F10),
    (0x7A, LogicalKey::F11),
    (0x7B, LogicalKey::F12),
    (0xBD, LogicalKey::Minus),        // VK_OEM_MINUS
    (0xBB, LogicalKey::Equal),        // VK_OEM_PLUS
    (0xDB, LogicalKey::LeftBracket),  // VK_OEM_4
    (0xDD, LogicalKey::RightBracket), // VK_OEM_6
    (0xDC, LogicalKey::Backslash),    // VK_OEM_5
    (0xBA, LogicalKey::Semicolon),    // VK_OEM_1
    (0xDE, LogicalKey::Quote),        // VK_OEM_7
    (0xC0, LogicalKey::Grave),        // VK_OEM_3
    (0xBC, LogicalKey::Comma),        // VK_OEM_COMMA
    (0xBE, LogicalKey::Period),       // VK_OEM_PERIOD
    (0xBF, LogicalKey::Slash),        // VK_OEM_2
];

/// 将 macOS `CGKeyCode` 转换为 [`LogicalKey`]（同时兼容左右修饰键码）。
#[must_use]
pub fn from_macos_keycode(code: u16) -> Option<LogicalKey> {
    match code {
        60 => Some(LogicalKey::Shift),
        62 => Some(LogicalKey::Control),
        61 => Some(LogicalKey::Option),
        54 => Some(LogicalKey::Command),
        _ => MAC_KEYMAP
            .iter()
            .find_map(|&(mac, logic)| (mac == code).then_some(logic)),
    }
}

/// 将 [`LogicalKey`] 转换为 macOS `CGKeyCode`。
#[must_use]
pub fn to_macos_keycode(key: LogicalKey) -> Option<u16> {
    MAC_KEYMAP
        .iter()
        .find_map(|&(mac, logic)| (logic == key).then_some(mac))
}

/// 将 Windows 虚拟键码（VK）转换为 [`LogicalKey`]（兼容左右修饰键及通用 VK）。
#[must_use]
pub fn from_windows_vk(vk: u16) -> Option<LogicalKey> {
    match vk {
        0x10 | 0xA1 => Some(LogicalKey::Shift), // VK_SHIFT / VK_RSHIFT
        0x11 | 0xA3 => Some(LogicalKey::Control), // VK_CONTROL / VK_RCONTROL
        0x12 | 0xA5 => Some(LogicalKey::Option), // VK_MENU / VK_RMENU
        0x5C => Some(LogicalKey::Command),      // VK_RWIN
        _ => WIN_KEYMAP
            .iter()
            .find_map(|&(w, logic)| (w == vk).then_some(logic)),
    }
}

/// 将 [`LogicalKey`] 转换为 Windows 虚拟键码（VK）。
#[must_use]
pub fn to_windows_vk(key: LogicalKey) -> Option<u16> {
    WIN_KEYMAP
        .iter()
        .find_map(|&(w, logic)| (logic == key).then_some(w))
}

/// 判断给定 Windows 虚拟键码是否需要附加 `KEYEVENTF_EXTENDEDKEY` 标志。
#[must_use]
pub const fn is_windows_extended_vk(vk: u16) -> bool {
    matches!(
        vk,
        0x21..=0x28 // PageUp, PageDown, End, Home, Arrow keys
            | 0x2D // Insert
            | 0x2E // Delete
            | 0x5B // LWin
            | 0x5C // RWin
            | 0xA3 // RCtrl
            | 0xA5 // RAlt
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_keymap_round_trips_all_entries() {
        for &(mac, logic) in MAC_KEYMAP {
            assert_eq!(from_macos_keycode(mac), Some(logic));
            assert_eq!(to_macos_keycode(logic), Some(mac));
        }
        assert_eq!(from_macos_keycode(60), Some(LogicalKey::Shift));
        assert_eq!(from_macos_keycode(54), Some(LogicalKey::Command));
    }

    #[test]
    fn windows_keymap_round_trips_all_entries() {
        for &(vk, logic) in WIN_KEYMAP {
            assert_eq!(from_windows_vk(vk), Some(logic));
            assert_eq!(to_windows_vk(logic), Some(vk));
        }
        // 左右修饰键及通用修饰键都应映射一致。
        assert_eq!(from_windows_vk(0xA1), Some(LogicalKey::Shift));
        assert_eq!(from_windows_vk(0xA3), Some(LogicalKey::Control));
        assert_eq!(from_windows_vk(0xA5), Some(LogicalKey::Option));
        assert_eq!(from_windows_vk(0x5C), Some(LogicalKey::Command));

        // 方向键/Delete/Win 键标记扩展键。
        assert!(is_windows_extended_vk(0x25));
        assert!(is_windows_extended_vk(0x2E));
        assert!(is_windows_extended_vk(0x5B));
        assert!(!is_windows_extended_vk(0x41));
    }

    #[test]
    fn mac_and_win_share_common_logical_keys() {
        for &(_, logic) in MAC_KEYMAP {
            assert!(
                to_windows_vk(logic).is_some(),
                "LogicalKey::{logic:?} missing Windows VK mapping"
            );
        }
    }
}
