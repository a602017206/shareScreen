//! 跨平台逻辑输入事件与强类型键码契约（经 `postcard` 二进制编码在 `StreamKind::Input` 上传输）。

use serde::{Deserialize, Serialize};

/// 跨机输入鼠标按键。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum MouseButton {
    /// 左键。
    Left = 1,
    /// 右键。
    Right = 2,
    /// 中键。
    Middle = 3,
    /// 侧键 1（后退）。
    X1 = 4,
    /// 侧键 2（前进）。
    X2 = 5,
}

/// 逻辑键码（平台无关枚举，由各 OS 适配器做双向映射）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum LogicalKey {
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    Num0,
    Num1,
    Num2,
    Num3,
    Num4,
    Num5,
    Num6,
    Num7,
    Num8,
    Num9,
    Space,
    Return,
    Tab,
    Escape,
    Backspace,
    Delete,
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    Left,
    Right,
    Up,
    Down,
    Shift,
    Control,
    Option,
    Command,
    CapsLock,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    Minus,
    Equal,
    LeftBracket,
    RightBracket,
    Backslash,
    Semicolon,
    Quote,
    Grave,
    Comma,
    Period,
    Slash,
}

impl LogicalKey {
    /// 是否属于需要在焦点离开时强制弹起的修饰键。
    #[must_use]
    pub const fn is_modifier(self) -> bool {
        matches!(
            self,
            Self::Shift | Self::Control | Self::Option | Self::Command
        )
    }

    /// 全部基础修饰键列表。
    pub const MODIFIERS: [Self; 4] = [Self::Shift, Self::Control, Self::Option, Self::Command];
}

/// 逻辑输入事件载荷。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum InputKind {
    /// 相对鼠标移动（像素/点增量）。
    MoveRel { dx: f64, dy: f64 },
    /// 绝对鼠标定位（`norm == true` 时 `x/y` 为 `0.0..=1.0` 归一化坐标）。
    MoveAbs { x: f64, y: f64, norm: bool },
    /// 鼠标按键按下或抬起。
    Button { button: MouseButton, down: bool },
    /// 滚轮滚动（行/像素增量）。
    Wheel { dx: f64, dy: f64 },
    /// 键盘按键按下或抬起。
    Key { code: LogicalKey, down: bool },
    /// 焦点进入目标机时的初始定位通知。
    FocusEnter { x: f64, y: f64, norm: bool },
    /// 焦点离开目标机通知（接收端弹起残留修饰键与鼠标键）。
    FocusLeave,
}

/// 跨机输入事件帧（携带主控世代号 `epoch` 用于防旧主脑输入注入）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InputEvent {
    /// 产生该事件时的 Controller 世代号；接收方拒绝 `epoch < current_epoch` 的事件。
    pub epoch: u64,
    /// 具体事件负载。
    pub kind: InputKind,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{FRAME_HEADER_LEN, decode_header, decode_payload, encode_frame};

    #[test]
    fn input_event_binary_round_trip() {
        let ev = InputEvent {
            epoch: 7,
            kind: InputKind::Key {
                code: LogicalKey::Command,
                down: true,
            },
        };
        let bytes = encode_frame(&ev).expect("encode input");
        let hdr: [u8; FRAME_HEADER_LEN] = bytes[..FRAME_HEADER_LEN].try_into().expect("hdr");
        let len = decode_header(hdr).expect("header");
        assert_eq!(len, bytes.len() - FRAME_HEADER_LEN);
        let decoded: InputEvent = decode_payload(&bytes[FRAME_HEADER_LEN..]).expect("decode");
        assert_eq!(decoded, ev);
    }

    #[test]
    fn modifier_classification_matches() {
        assert!(LogicalKey::Shift.is_modifier());
        assert!(LogicalKey::Command.is_modifier());
        assert!(!LogicalKey::A.is_modifier());
        assert!(!LogicalKey::CapsLock.is_modifier());
    }
}
