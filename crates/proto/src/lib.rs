//! shareScreen 协议与前后端共享契约类型。
//!
//! 本 crate 保持纯逻辑、零平台和异步运行时依赖，供 `core`、`net`、`node` 与 `src-tauri` 复用。

pub mod frame;
pub mod input;
pub mod remote;
pub mod transfer;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// 当前协议主版本号；握手与帧头均携带该版本，不兼容时拒绝连接。
pub const PROTOCOL_MAJOR_VERSION: u16 = 1;

/// 默认局域网 QUIC 监听端口。
pub const DEFAULT_PORT: u16 = 17890;

/// 备用局域网 UDP 发现广播端口（mDNS 不可用时兜底）。
pub const BROADCAST_PORT: u16 = 17891;

/// mDNS / DNS-SD 服务类型。
pub const MDNS_SERVICE_TYPE: &str = "_sharescreen._udp.local.";

/// QUIC 连接内每条流的首字节用途标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum StreamKind {
    /// 控制面双向流（握手、配对、集群同步、心跳）。
    Control = 1,
    /// 键鼠输入事件流（R2 启用）。
    Input = 2,
    /// 跨机文件传输流（R5 启用）。
    File = 3,
    /// 远程桌面视频帧流。
    RemoteDesktop = 4,
}

impl StreamKind {
    /// 编码为单字节流类型标记。
    #[must_use]
    pub const fn to_byte(self) -> u8 {
        self as u8
    }

    /// 从首字节解码流类型；未知字节返回 `None`。
    #[must_use]
    pub const fn from_byte(raw: u8) -> Option<Self> {
        match raw {
            1 => Some(Self::Control),
            2 => Some(Self::Input),
            3 => Some(Self::File),
            4 => Some(Self::RemoteDesktop),
            _ => None,
        }
    }
}

/// 单个显示器的几何信息（握手中交换，供 R2/R3 精确计算跨屏坐标）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayInfo {
    /// 显示器编号。
    pub id: u32,
    /// 逻辑宽度（像素/点）。
    pub width: u32,
    /// 逻辑高度（像素/点）。
    pub height: u32,
    /// 虚拟桌面左上角 X 坐标。
    pub origin_x: i32,
    /// 虚拟桌面左上角 Y 坐标。
    pub origin_y: i32,
    /// 缩放系数千分比（如 `2000` 表示 2.0x HiDPI）。
    pub scale_factor_milli: u32,
    /// 是否为主显示器。
    pub primary: bool,
}

impl DisplayInfo {
    /// 构造默认主显示器占位（1920x1080 @ 1.0x）。
    #[must_use]
    pub const fn default_primary() -> Self {
        Self {
            id: 0,
            width: 1920,
            height: 1080,
            origin_x: 0,
            origin_y: 0,
            scale_factor_milli: 1000,
            primary: true,
        }
    }
}

/// 主控热切换时的焦点处理策略。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FocusSwitchPolicy {
    /// 保持当前焦点机不变，仅切换输入主控来源。
    KeepFocus,
    /// 热切换主控后将焦点拉回新主控本机（默认，避免夺取主控后本机鼠标被锁到对端）。
    #[default]
    ReturnHome,
}

/// 控制面消息枚举（经 `postcard` 编码在 `Control` 双向流上传输）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControlMessage {
    /// 建连后首包，交换设备身份、证书指纹与显示器信息。
    Hello {
        device_id: String,
        name: String,
        os: String,
        protocol_version: u16,
        fingerprint: String,
        port: u16,
        displays: Vec<DisplayInfo>,
    },
    /// 携带 6 位配对码发起首次信任请求。
    PairRequest {
        code: String,
        device_id: String,
        name: String,
        fingerprint: String,
    },
    /// 配对结果响应。
    PairResponse { ok: bool, message: String },
    /// 集群主控、世代、焦点与成员快照同步。
    ClusterSync(ClusterSyncPayload),
    /// 屏幕邻接布局同步（由高版本号覆盖低版本号）。
    LayoutSync(LayoutSnapshot),
    /// 任意节点声明夺取主控权（epoch 单调递增）。
    ControllerClaim {
        new_controller_id: String,
        epoch: u64,
        policy: FocusSwitchPolicy,
    },
    /// 当前主控主动将主控权移交给指定在线节点。
    ControllerHandoff {
        from_id: String,
        to_id: String,
        epoch: u64,
        policy: FocusSwitchPolicy,
    },
    /// 跨机拖拽开始信令（携带拖起的文件名摘要）。
    DragBegin {
        source_id: String,
        files: Vec<String>,
    },
    /// 跨机拖拽取消信令。
    DragCancel { source_id: String },
    /// 请求开启远程桌面屏幕推流。
    RemoteStart {
        display_id: u32,
        max_width: u16,
        fps: u8,
        quality: u8,
    },
    /// 动态调整远程桌面推流参数（多显示器切换 / 自适应码率）。
    RemoteAdjust {
        display_id: u32,
        max_width: u16,
        fps: u8,
        quality: u8,
    },
    /// 停止远程桌面屏幕推流。
    RemoteStop,
    /// 远程桌面窗口内鼠标/键盘事件回传。
    RemoteInput(crate::remote::RemoteInputEvent),
    /// 双向剪贴板文本同步。
    ClipboardSync { seq: u64, text: String },
    /// 周期心跳探活。
    Heartbeat { ts_unix_secs: i64 },
    /// 心跳应答。
    HeartbeatAck { ts_unix_secs: i64 },
}

/// 集群成员信息（用于节点间控制面同步）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberInfo {
    /// 设备唯一标识。
    pub device_id: String,
    /// 设备可读名称。
    pub name: String,
    /// 操作系统标识。
    pub os: String,
    /// 当前是否在线。
    pub online: bool,
    /// TLS 证书 SHA-256 指纹（小写十六进制）。
    pub fingerprint: String,
    /// 设备显示器列表。
    pub displays: Vec<DisplayInfo>,
}

/// `ClusterSync` 载荷。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterSyncPayload {
    /// 当前主控（Controller）设备 ID。
    pub controller_id: String,
    /// 单调递增主控世代号。
    pub epoch: u64,
    /// 当前焦点（Focus）设备 ID。
    pub focus_id: String,
    /// 已知成员快照列表。
    pub members: Vec<MemberInfo>,
}

/// 跨机同步的屏幕邻接布局快照。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutSnapshot {
    /// 单调递增布局版本号，防止旧快照覆盖新修改。
    pub version: u64,
    /// 邻接边表（`deviceId -> side -> neighborId`）。
    pub edges: BTreeMap<String, BTreeMap<Side, String>>,
}

/// 屏幕邻接方向，与前端布局选择及序列化字段保持一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    /// 当前设备左侧。
    Left,
    /// 当前设备右侧。
    Right,
    /// 当前设备上方。
    Up,
    /// 当前设备下方。
    Down,
}

impl Side {
    /// 返回与当前方向相反的对侧方向，用于维护双向邻接边。
    #[must_use]
    pub const fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            Self::Up => Self::Down,
            Self::Down => Self::Up,
        }
    }
}

/// 应用基础信息快照，展示在主界面顶部和关于信息中。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    /// 应用显示名称。
    pub name: String,
    /// 语义化版本号（如 `0.4.0`）。
    pub version: String,
    /// 运行操作系统标识（`macos` / `windows` / `linux`）。
    pub platform: String,
    /// 当前界面语言（默认 `zh-CN`）。
    pub locale: String,
    /// 应用简述。
    pub description: String,
}

/// 当前平台的支持态势摘要。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformStatus {
    /// 平台可读名称（`macOS` / `Windows` / `Linux`）。
    pub os: String,
    /// 是否属于首发支持平台（macOS / Windows 为 true，Linux 后置为 false）。
    pub supported: bool,
    /// 键鼠捕获与注入是否已就绪。
    pub input_ready: bool,
    /// 跨机文件拖拽是否已就绪。
    pub drag_drop_ready: bool,
    /// 面向用户的中文状态说明。
    pub message: String,
}

/// 集群状态快照，用于概览页和托盘菜单展示。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterSnapshot {
    /// 本机设备唯一标识。
    pub self_id: String,
    /// 本机设备显示名称。
    pub self_name: String,
    /// 当前输入主控（Controller）设备标识。
    pub controller_id: String,
    /// 主控世代号，单调递增以防止双主脑。
    pub epoch: u64,
    /// 当前输入焦点（Focus）设备标识。
    pub focus_id: String,
    /// 本机监听端口（未启动监听时为 0）。
    pub port: u16,
    /// 当前配对码（未开放配对时为空）。
    pub pairing_code: String,
    /// 是否处于配对窗口中。
    pub pairing_active: bool,
    /// 配对过期时间戳（Unix 秒）。
    pub pairing_expiry: i64,
    /// 平台输入权限缺失提示；空字符串表示已满足或无需额外授权。
    pub input_permission: String,
    /// 本机键鼠捕获是否处于启用状态。
    pub input_enabled: bool,
    /// 主控热切换时的焦点策略。
    pub focus_policy: FocusSwitchPolicy,
    /// 全局夺取主控热键表达式。
    pub claim_hotkey: String,
}

/// 设备列表中的单个节点视图。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSummary {
    /// 设备唯一标识。
    pub device_id: String,
    /// 设备显示名称。
    pub name: String,
    /// 局域网主机地址。
    pub host: String,
    /// 通信端口。
    pub port: u16,
    /// 设备操作系统标识。
    pub os: String,
    /// 是否在线。
    pub online: bool,
    /// 是否已配对信任。
    pub trusted: bool,
    /// 是否已建立活跃会话。
    pub connected: bool,
    /// 发现来源（`self` / `mdns` / `udp`）。
    pub source: String,
    /// 设备证书指纹摘要。
    pub fingerprint: String,
    /// 是否为本机。
    pub is_self: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_opposite_is_symmetric() {
        for side in [Side::Left, Side::Right, Side::Up, Side::Down] {
            assert_eq!(side.opposite().opposite(), side);
        }
    }

    #[test]
    fn side_serializes_as_lowercase() {
        let raw = serde_json::to_string(&Side::Right).expect("serialize Side");
        assert_eq!(raw, "\"right\"");
        let parsed: Side = serde_json::from_str(&raw).expect("deserialize Side");
        assert_eq!(parsed, Side::Right);
    }

    #[test]
    fn stream_kind_round_trip() {
        for kind in [StreamKind::Control, StreamKind::Input, StreamKind::File] {
            assert_eq!(StreamKind::from_byte(kind.to_byte()), Some(kind));
        }
        assert_eq!(StreamKind::from_byte(0), None);
        assert_eq!(StreamKind::from_byte(99), None);
    }
}
