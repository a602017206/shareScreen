//! shareScreen 纯逻辑核心状态：配置模型、集群主控/焦点状态与屏幕邻接图。
//!
//! 约束：本 crate 禁止引入 Tokio 或任何平台 API，确保在全部操作系统上可独立单测。

pub mod focus;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sharescreen_proto::transfer::ConflictPolicy;
use sharescreen_proto::{
    ClusterSnapshot, ClusterSyncPayload, DisplayInfo, FocusSwitchPolicy, LayoutSnapshot,
    MemberInfo, Side,
};

/// 默认界面语言。
pub const DEFAULT_LOCALE: &str = "zh-CN";

/// 默认全局夺取主控热键。
pub const DEFAULT_CLAIM_HOTKEY: &str = "CommandOrControl+Shift+S";

/// 规范化语言标识；未知值回落为 `zh-CN`。
#[must_use]
pub fn normalize_locale(raw: &str) -> &'static str {
    if raw.eq_ignore_ascii_case("en") || raw.to_ascii_lowercase().starts_with("en-") {
        "en"
    } else {
        DEFAULT_LOCALE
    }
}

/// 持久化到本机的基础配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    /// 界面语言（`zh-CN` 或 `en`）。
    #[serde(default = "default_locale_string")]
    pub locale: String,
    /// 主控热切换焦点策略。
    #[serde(default)]
    pub focus_policy: FocusSwitchPolicy,
    /// 夺取主控全局热键。
    #[serde(default = "default_claim_hotkey_string")]
    pub claim_hotkey: String,
    /// 跨机文件默认落盘目录（为空时使用系统下载目录）。
    #[serde(default)]
    pub download_dir: String,
    /// 同名文件冲突策略。
    #[serde(default)]
    pub conflict_policy: ConflictPolicy,
}

fn default_locale_string() -> String {
    DEFAULT_LOCALE.to_owned()
}

fn default_claim_hotkey_string() -> String {
    DEFAULT_CLAIM_HOTKEY.to_owned()
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            locale: default_locale_string(),
            focus_policy: FocusSwitchPolicy::default(),
            claim_hotkey: default_claim_hotkey_string(),
            download_dir: String::new(),
            conflict_policy: ConflictPolicy::default(),
        }
    }
}

/// 集群状态：维护成员列表、主控（Controller）、世代（epoch）与焦点（Focus）。
#[derive(Debug, Clone)]
pub struct ClusterState {
    self_id: String,
    self_name: String,
    controller_id: String,
    epoch: u64,
    focus_id: String,
    members: BTreeMap<String, MemberInfo>,
}

impl ClusterState {
    /// 创建以本机为初始主控与焦点的集群状态。
    #[must_use]
    pub fn new(
        self_id: impl Into<String>,
        self_name: impl Into<String>,
        self_os: impl Into<String>,
        self_fingerprint: impl Into<String>,
        self_displays: Vec<DisplayInfo>,
    ) -> Self {
        let id = self_id.into();
        let name = self_name.into();
        let mut members = BTreeMap::new();
        members.insert(
            id.clone(),
            MemberInfo {
                device_id: id.clone(),
                name: name.clone(),
                os: self_os.into(),
                online: true,
                fingerprint: self_fingerprint.into(),
                displays: if self_displays.is_empty() {
                    vec![DisplayInfo::default_primary()]
                } else {
                    self_displays
                },
            },
        );
        Self {
            controller_id: id.clone(),
            focus_id: id.clone(),
            self_id: id,
            self_name: name,
            epoch: 1,
            members,
        }
    }

    /// 导出供前端和托盘展示的状态快照。
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn snapshot(
        &self,
        port: u16,
        pairing_code: String,
        pairing_active: bool,
        pairing_expiry: i64,
        input_permission: String,
        input_enabled: bool,
        focus_policy: FocusSwitchPolicy,
        claim_hotkey: String,
    ) -> ClusterSnapshot {
        ClusterSnapshot {
            self_id: self.self_id.clone(),
            self_name: self.self_name.clone(),
            controller_id: self.controller_id.clone(),
            epoch: self.epoch,
            focus_id: self.focus_id.clone(),
            port,
            pairing_code,
            pairing_active,
            pairing_expiry,
            input_permission,
            input_enabled,
            focus_policy,
            claim_hotkey,
        }
    }

    /// 导出发送给对端的集群同步包。
    #[must_use]
    pub fn sync_payload(&self) -> ClusterSyncPayload {
        ClusterSyncPayload {
            controller_id: self.controller_id.clone(),
            epoch: self.epoch,
            focus_id: self.focus_id.clone(),
            members: self.members.values().cloned().collect(),
        }
    }

    /// 合并对端发来的 `ClusterSync`：
    /// - 更高 `epoch` 直接采纳对端主控与焦点；
    /// - 相同 `epoch` 时按 `controller_id` 字典序较小者胜出，避免两台初启设备双主脑。
    pub fn apply_remote(&mut self, remote: ClusterSyncPayload) {
        let adopt_controller = remote.epoch > self.epoch
            || (remote.epoch == self.epoch
                && !remote.controller_id.is_empty()
                && remote.controller_id < self.controller_id);

        if adopt_controller {
            self.epoch = remote.epoch;
            self.controller_id = remote.controller_id;
            if !remote.focus_id.is_empty() {
                self.focus_id = remote.focus_id;
            }
        }

        for incoming in remote.members {
            if incoming.device_id == self.self_id {
                continue;
            }
            match self.members.get_mut(&incoming.device_id) {
                Some(existing) => {
                    existing.name = incoming.name;
                    existing.os = incoming.os;
                    if !incoming.fingerprint.is_empty() {
                        existing.fingerprint = incoming.fingerprint;
                    }
                    if incoming.online {
                        existing.online = true;
                    }
                    if !incoming.displays.is_empty() {
                        existing.displays = incoming.displays;
                    }
                }
                None => {
                    self.members.insert(incoming.device_id.clone(), incoming);
                }
            }
        }
    }

    /// 插入或更新单个成员（例如握手完成后写入对端身份与显示器信息）。
    pub fn upsert_member(&mut self, member: MemberInfo) {
        self.members.insert(member.device_id.clone(), member);
    }

    /// 更新成员在线状态；
    /// - 若掉线者是 Focus（且非 Controller）：焦点回落到当前 Controller；
    /// - 若掉线者是 Controller：在剩余在线成员中按 `device_id` 字典序最小者进行确定性选举并递增 epoch。
    pub fn set_online(&mut self, device_id: &str, online: bool) {
        if let Some(member) = self.members.get_mut(device_id) {
            member.online = online;
        }
        if !online {
            if self.controller_id == device_id {
                let elected = self
                    .members
                    .values()
                    .filter(|m| m.online && m.device_id != device_id)
                    .map(|m| m.device_id.as_str())
                    .min()
                    .unwrap_or(&self.self_id)
                    .to_owned();
                self.controller_id = elected;
                self.epoch = self.epoch.saturating_add(1);
                if self.focus_id == device_id {
                    self.focus_id.clone_from(&self.controller_id);
                }
            } else if self.focus_id == device_id {
                self.focus_id.clone_from(&self.controller_id);
            }
        }
    }

    /// 本机声明夺取主控权：递增 `epoch` 并更新 `controller_id`；若策略为 `ReturnHome` 则拉回焦点。
    pub fn begin_local_claim(&mut self, policy: FocusSwitchPolicy) -> u64 {
        self.epoch = self.epoch.saturating_add(1);
        self.controller_id.clone_from(&self.self_id);
        if policy == FocusSwitchPolicy::ReturnHome {
            self.focus_id.clone_from(&self.self_id);
        }
        self.epoch
    }

    /// 当前主控主动将主控权移交给指定在线节点 `target_id`；不满足条件返回 `None`。
    pub fn begin_local_handoff(
        &mut self,
        target_id: &str,
        policy: FocusSwitchPolicy,
    ) -> Option<u64> {
        if !self.is_controller() || target_id == self.self_id {
            return None;
        }
        let target_online = self.members.get(target_id).is_some_and(|m| m.online);
        if !target_online {
            return None;
        }
        self.epoch = self.epoch.saturating_add(1);
        self.controller_id = target_id.to_owned();
        if policy == FocusSwitchPolicy::ReturnHome {
            self.focus_id = target_id.to_owned();
        }
        Some(self.epoch)
    }

    /// 应用远端发来的 `ControllerClaim` 或 `ControllerHandoff`：
    /// 更高 `epoch` 直接采纳；同 `epoch` 按 `new_controller_id` 字典序较小者打破平局；旧 `epoch` 拒绝。
    pub fn apply_controller_switch(
        &mut self,
        new_controller_id: &str,
        epoch: u64,
        policy: FocusSwitchPolicy,
    ) -> bool {
        if new_controller_id.is_empty() {
            return false;
        }
        let accept = epoch > self.epoch
            || (epoch == self.epoch && new_controller_id < self.controller_id.as_str());
        if !accept {
            return false;
        }
        self.epoch = epoch;
        self.controller_id = new_controller_id.to_owned();
        if policy == FocusSwitchPolicy::ReturnHome {
            self.focus_id = new_controller_id.to_owned();
        }
        true
    }

    /// 返回当前已知成员列表。
    #[must_use]
    pub fn members(&self) -> Vec<MemberInfo> {
        self.members.values().cloned().collect()
    }

    /// 本机设备 ID。
    #[must_use]
    pub fn self_id(&self) -> &str {
        &self.self_id
    }

    /// 本机设备名称。
    #[must_use]
    pub fn self_name(&self) -> &str {
        &self.self_name
    }

    /// 当前主控设备 ID。
    #[must_use]
    pub fn controller_id(&self) -> &str {
        &self.controller_id
    }

    /// 当前世代号。
    #[must_use]
    pub const fn epoch(&self) -> u64 {
        self.epoch
    }

    /// 当前焦点设备 ID。
    #[must_use]
    pub fn focus_id(&self) -> &str {
        &self.focus_id
    }

    /// 本机是否为当前主控。
    #[must_use]
    pub fn is_controller(&self) -> bool {
        self.controller_id == self.self_id
    }

    /// 更新当前焦点设备 ID（由本地边缘穿越或远端 FocusEnter 触发）。
    pub fn set_focus(&mut self, focus_id: impl Into<String>) {
        let id = focus_id.into();
        if !id.is_empty() {
            self.focus_id = id;
        }
    }
}

/// 屏幕邻接图（带版本号，支持本地修改与跨机同步合并）。
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutGraph {
    version: u64,
    edges: BTreeMap<String, BTreeMap<Side, String>>,
}

impl LayoutGraph {
    /// 设置 `from` 在 `side` 方向的邻居为 `to`，并同步维护反向对称边与递增版本号。
    pub fn set_neighbor(&mut self, from: &str, side: Side, to: &str) {
        if from.is_empty() || to.is_empty() || from == to {
            return;
        }
        self.edges
            .entry(from.to_owned())
            .or_default()
            .insert(side, to.to_owned());
        self.edges
            .entry(to.to_owned())
            .or_default()
            .insert(side.opposite(), from.to_owned());
        self.version = self.version.saturating_add(1);
    }

    /// 查询某设备指定方向的邻居 ID。
    #[must_use]
    pub fn neighbor(&self, from: &str, side: Side) -> Option<&str> {
        self.edges
            .get(from)
            .and_then(|sides| sides.get(&side))
            .map(String::as_str)
    }

    /// 清空全部邻接关系并递增版本号。
    pub fn clear(&mut self) {
        self.edges.clear();
        self.version = self.version.saturating_add(1);
    }

    /// 导出供前端展示的邻接表（`deviceId -> side -> neighborId`）。
    #[must_use]
    pub fn edges_snapshot(&self) -> BTreeMap<String, BTreeMap<Side, String>> {
        self.edges.clone()
    }

    /// 导出带版本号的跨机同步快照。
    #[must_use]
    pub fn sync_snapshot(&self) -> LayoutSnapshot {
        LayoutSnapshot {
            version: self.version,
            edges: self.edges.clone(),
        }
    }

    /// 合并远端布局快照；仅当远端 `version > self.version` 时覆盖，返回是否发生了更新。
    pub fn apply_remote(&mut self, remote: LayoutSnapshot) -> bool {
        if remote.version > self.version {
            self.version = remote.version;
            self.edges = remote.edges;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_locale_defaults_to_zh_cn() {
        assert_eq!(normalize_locale(""), "zh-CN");
        assert_eq!(normalize_locale("zh-CN"), "zh-CN");
        assert_eq!(normalize_locale("fr"), "zh-CN");
        assert_eq!(normalize_locale("en"), "en");
        assert_eq!(normalize_locale("en-US"), "en");
    }

    #[test]
    fn layout_graph_maintains_symmetric_edges() {
        let mut graph = LayoutGraph::default();
        graph.set_neighbor("mac", Side::Right, "win");
        assert_eq!(graph.neighbor("mac", Side::Right), Some("win"));
        assert_eq!(graph.neighbor("win", Side::Left), Some("mac"));

        graph.clear();
        assert_eq!(graph.neighbor("mac", Side::Right), None);
    }

    #[test]
    fn cluster_state_resolves_epoch_and_tie_break() {
        let mut state = ClusterState::new("dev-b", "B", "macos", "fp-b", vec![]);
        assert!(state.is_controller());
        assert_eq!(state.epoch(), 1);

        // 同 epoch 时字典序更小的 dev-a 成为主控，避免双主脑。
        state.apply_remote(ClusterSyncPayload {
            controller_id: "dev-a".to_owned(),
            epoch: 1,
            focus_id: "dev-a".to_owned(),
            members: vec![
                MemberInfo {
                    device_id: "dev-a".to_owned(),
                    name: "A".to_owned(),
                    os: "windows".to_owned(),
                    online: true,
                    fingerprint: "fp-a".to_owned(),
                    displays: vec![DisplayInfo::default_primary()],
                },
                MemberInfo {
                    device_id: "dev-c".to_owned(),
                    name: "C".to_owned(),
                    os: "macos".to_owned(),
                    online: true,
                    fingerprint: "fp-c".to_owned(),
                    displays: vec![DisplayInfo::default_primary()],
                },
            ],
        });
        assert_eq!(state.controller_id(), "dev-a");
        assert!(!state.is_controller());

        // 主控 dev-a 掉线时，剩余在线节点 dev-b 与 dev-c 按字典序确定性选出 dev-b。
        state.set_online("dev-a", false);
        assert!(state.is_controller());
        assert_eq!(state.epoch(), 2);
        assert_eq!(state.focus_id(), "dev-b");
    }

    #[test]
    fn cluster_claim_and_handoff_respect_epoch_and_policy() {
        let mut state = ClusterState::new("dev-a", "A", "macos", "fp-a", vec![]);
        state.upsert_member(MemberInfo {
            device_id: "dev-b".to_owned(),
            name: "B".to_owned(),
            os: "windows".to_owned(),
            online: true,
            fingerprint: "fp-b".to_owned(),
            displays: vec![DisplayInfo::default_primary()],
        });
        state.set_focus("dev-b");

        // KeepFocus 移交：主控变成 dev-b，焦点保持 dev-b。
        let ep = state
            .begin_local_handoff("dev-b", FocusSwitchPolicy::KeepFocus)
            .expect("handoff to dev-b");
        assert_eq!(ep, 2);
        assert_eq!(state.controller_id(), "dev-b");
        assert_eq!(state.focus_id(), "dev-b");

        // 旧 epoch Claim 应被拒绝。
        assert!(!state.apply_controller_switch("dev-c", 1, FocusSwitchPolicy::ReturnHome));
        assert_eq!(state.controller_id(), "dev-b");

        // ReturnHome 夺取：主控变成 dev-c，焦点拉回 dev-c。
        assert!(state.apply_controller_switch("dev-c", 3, FocusSwitchPolicy::ReturnHome));
        assert_eq!(state.controller_id(), "dev-c");
        assert_eq!(state.focus_id(), "dev-c");
    }
}
