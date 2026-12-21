//! 多跳焦点状态机：管理全局唯一 Focus、边缘穿越、比例坐标映射与修饰键清理。
//!
//! 约束：纯逻辑模块，不依赖平台钩子或网络 IO，供本地输入回调同步调用。

use std::collections::{BTreeMap, BTreeSet};

use sharescreen_proto::Side;
use sharescreen_proto::input::{InputEvent, InputKind, LogicalKey};

use crate::LayoutGraph;

/// 屏幕逻辑尺寸（像素/点）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenSize {
    pub width: f64,
    pub height: f64,
}

impl Default for ScreenSize {
    fn default() -> Self {
        Self {
            width: 1920.0,
            height: 1080.0,
        }
    }
}

/// 焦点状态机对单次本地输入事件的处理决策。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FocusDecision {
    /// 是否需要吞掉本机原生事件（当焦点在远程或刚发生穿越时为 `true`）。
    pub suppress: bool,
    /// 需要向指定目标机发出的事件列表（例如先对旧焦点发 `FocusLeave` 再对新焦点发 `FocusEnter`，或普通输入转发）。
    pub outbound: Vec<(String, InputEvent)>,
    /// 若焦点回到本机，需要将本机系统光标定位到的坐标 `(x, y)`。
    pub warp_home: Option<(f64, f64)>,
    /// 若发生焦点切换，记录新焦点设备 ID，便于同步 UI 与光标隐藏状态。
    pub focus_changed: Option<String>,
}

/// 多跳焦点状态机。
///
/// 支持 `self -> B -> C` 多跳连续穿越，并根据各节点的真实 [`ScreenSize`]
/// 在穿越边界时按比例换算另一侧屏幕的入口坐标。
#[derive(Debug, Clone)]
pub struct FocusMachine {
    self_id: String,
    focus_id: String,
    screens: BTreeMap<String, ScreenSize>,
    remote_x: f64,
    remote_y: f64,
    mods_down: BTreeSet<LogicalKey>,
}

impl FocusMachine {
    /// 创建焦点状态机，初始焦点位于本机。
    #[must_use]
    pub fn new(self_id: impl Into<String>, self_screen: ScreenSize) -> Self {
        let id = self_id.into();
        let mut screens = BTreeMap::new();
        screens.insert(id.clone(), sanitize_screen(self_screen));
        Self {
            self_id: id.clone(),
            focus_id: id,
            screens,
            remote_x: 0.0,
            remote_y: 0.0,
            mods_down: BTreeSet::new(),
        }
    }

    /// 当前焦点所在设备 ID。
    #[must_use]
    pub fn focus_id(&self) -> &str {
        &self.focus_id
    }

    /// 当前焦点是否位于本机。
    #[must_use]
    pub fn is_local(&self) -> bool {
        self.focus_id == self.self_id
    }

    /// 同步外部变更的全局焦点 ID（例如主控热切换 KeepFocus 接管当前焦点）。
    pub fn sync_focus(&mut self, focus_id: impl Into<String>) {
        let id = focus_id.into();
        if !id.is_empty() && self.focus_id != id {
            let screen = self.screen_of(&id);
            self.focus_id = id;
            self.remote_x = screen.width / 2.0;
            self.remote_y = screen.height / 2.0;
            self.mods_down.clear();
        }
    }

    /// 更新指定设备的真实屏幕尺寸（来自本机枚举或对端握手交换）。
    pub fn set_screen(&mut self, device_id: impl Into<String>, screen: ScreenSize) {
        self.screens
            .insert(device_id.into(), sanitize_screen(screen));
    }

    /// 查询设备屏幕尺寸，未知设备回落默认 `1920x1080`。
    #[must_use]
    pub fn screen_of(&self, device_id: &str) -> ScreenSize {
        self.screens.get(device_id).copied().unwrap_or_default()
    }

    /// 强制将焦点切回本机（例如失去 Controller 权限、关闭捕获或当前焦点机掉线时）。
    ///
    /// 若原焦点在远程机，返回需要发送给原焦点机的修饰键释放与 `FocusLeave` 帧。
    pub fn return_home(&mut self, epoch: u64) -> Vec<(String, InputEvent)> {
        if self.focus_id == self.self_id {
            self.mods_down.clear();
            return Vec::new();
        }
        let old = std::mem::replace(&mut self.focus_id, self.self_id.clone());
        self.release_modifiers_events(&old, epoch)
    }

    /// 处理一条本地捕获到的输入事件，返回同步抑制决策与待转发事件。
    pub fn handle_local(
        &mut self,
        layout: &LayoutGraph,
        ev: InputKind,
        cursor_x: f64,
        cursor_y: f64,
        epoch: u64,
    ) -> FocusDecision {
        if let InputKind::Key { code, down } = ev {
            if down {
                self.mods_down.insert(code);
            } else {
                self.mods_down.remove(&code);
            }
        }

        if self.focus_id == self.self_id {
            let self_screen = self.screen_of(&self.self_id);
            if matches!(ev, InputKind::MoveRel { .. } | InputKind::MoveAbs { .. })
                && let Some(side) = edge_side(cursor_x, cursor_y, self_screen)
                && let Some(next_id) = layout.neighbor(&self.self_id, side)
            {
                let next_id = next_id.to_owned();
                let target_screen = self.screen_of(&next_id);
                let (nx, ny) = enter_pos(side, cursor_x, cursor_y, self_screen, target_screen);
                self.focus_id.clone_from(&next_id);
                self.remote_x = nx;
                self.remote_y = ny;
                self.mods_down.clear();

                let enter = InputEvent {
                    epoch,
                    kind: InputKind::FocusEnter {
                        x: nx / target_screen.width,
                        y: ny / target_screen.height,
                        norm: true,
                    },
                };
                return FocusDecision {
                    suppress: true,
                    outbound: vec![(next_id.clone(), enter)],
                    warp_home: None,
                    focus_changed: Some(next_id),
                };
            }
            return FocusDecision::default();
        }

        // 焦点当前位于远程机 `cur`：先在 `cur` 的虚拟坐标空间中移动并判断是否越界到其他邻居。
        let cur = self.focus_id.clone();
        let cur_screen = self.screen_of(&cur);

        if let InputKind::MoveRel { dx, dy } = ev {
            self.remote_x = (self.remote_x + dx).clamp(0.0, cur_screen.width - 1.0);
            self.remote_y = (self.remote_y + dy).clamp(0.0, cur_screen.height - 1.0);

            if let Some(side) = edge_side(self.remote_x, self.remote_y, cur_screen)
                && let Some(next_id) = layout.neighbor(&cur, side)
            {
                let next_id = next_id.to_owned();
                let mut outbound = self.release_modifiers_events(&cur, epoch);

                if next_id == self.self_id {
                    let self_screen = self.screen_of(&self.self_id);
                    let (hx, hy) =
                        enter_pos(side, self.remote_x, self.remote_y, cur_screen, self_screen);
                    self.focus_id.clone_from(&self.self_id);
                    return FocusDecision {
                        suppress: true,
                        outbound,
                        warp_home: Some((hx, hy)),
                        focus_changed: Some(self.self_id.clone()),
                    };
                }

                // 多跳穿越：`cur` -> 第三台设备 `next_id`。
                let next_screen = self.screen_of(&next_id);
                let (nx, ny) =
                    enter_pos(side, self.remote_x, self.remote_y, cur_screen, next_screen);
                self.focus_id.clone_from(&next_id);
                self.remote_x = nx;
                self.remote_y = ny;

                outbound.push((
                    next_id.clone(),
                    InputEvent {
                        epoch,
                        kind: InputKind::FocusEnter {
                            x: nx / next_screen.width,
                            y: ny / next_screen.height,
                            norm: true,
                        },
                    },
                ));
                return FocusDecision {
                    suppress: true,
                    outbound,
                    warp_home: None,
                    focus_changed: Some(next_id),
                };
            }
        }

        FocusDecision {
            suppress: true,
            outbound: vec![(cur, InputEvent { epoch, kind: ev })],
            warp_home: None,
            focus_changed: None,
        }
    }

    fn release_modifiers_events(
        &mut self,
        target_id: &str,
        epoch: u64,
    ) -> Vec<(String, InputEvent)> {
        let mut events = Vec::with_capacity(self.mods_down.len() + 1);
        for key in self.mods_down.iter().copied() {
            events.push((
                target_id.to_owned(),
                InputEvent {
                    epoch,
                    kind: InputKind::Key {
                        code: key,
                        down: false,
                    },
                },
            ));
        }
        self.mods_down.clear();
        events.push((
            target_id.to_owned(),
            InputEvent {
                epoch,
                kind: InputKind::FocusLeave,
            },
        ));
        events
    }
}

fn sanitize_screen(screen: ScreenSize) -> ScreenSize {
    ScreenSize {
        width: if screen.width >= 100.0 {
            screen.width
        } else {
            1920.0
        },
        height: if screen.height >= 100.0 {
            screen.height
        } else {
            1080.0
        },
    }
}

fn edge_side(x: f64, y: f64, screen: ScreenSize) -> Option<Side> {
    const EDGE_PAD: f64 = 2.0;
    if screen.width <= EDGE_PAD * 2.0 || screen.height <= EDGE_PAD * 2.0 {
        return None;
    }
    if x >= screen.width - EDGE_PAD {
        Some(Side::Right)
    } else if x <= EDGE_PAD {
        Some(Side::Left)
    } else if y <= EDGE_PAD {
        Some(Side::Up)
    } else if y >= screen.height - EDGE_PAD {
        Some(Side::Down)
    } else {
        None
    }
}

/// 根据源屏幕和目标屏幕尺寸，按比例计算穿越后的入口像素坐标。
fn enter_pos(side: Side, src_x: f64, src_y: f64, src: ScreenSize, dst: ScreenSize) -> (f64, f64) {
    const ENTRY_INSET: f64 = 4.0;
    let ratio_x = (src_x / src.width).clamp(0.0, 1.0);
    let ratio_y = (src_y / src.height).clamp(0.0, 1.0);

    let (x, y) = match side {
        Side::Right => (ENTRY_INSET, ratio_y * dst.height),
        Side::Left => (dst.width - ENTRY_INSET - 1.0, ratio_y * dst.height),
        Side::Down => (ratio_x * dst.width, ENTRY_INSET),
        Side::Up => (ratio_x * dst.width, dst.height - ENTRY_INSET - 1.0),
    };
    (
        x.clamp(0.0, dst.width - 1.0),
        y.clamp(0.0, dst.height - 1.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_crosses_proportional_between_different_resolutions_and_returns_home() {
        let mut layout = LayoutGraph::default();
        layout.set_neighbor("mac", Side::Right, "win");

        let mut fm = FocusMachine::new(
            "mac",
            ScreenSize {
                width: 1920.0,
                height: 1080.0,
            },
        );
        fm.set_screen(
            "win",
            ScreenSize {
                width: 2560.0,
                height: 1440.0,
            },
        );

        // 从 1080p 右边缘中点 (50%) 穿越到 1440p 左边缘。
        let enter = fm.handle_local(
            &layout,
            InputKind::MoveRel { dx: 10.0, dy: 0.0 },
            1919.0,
            540.0,
            1,
        );
        assert!(enter.suppress);
        assert_eq!(fm.focus_id(), "win");
        assert_eq!(enter.focus_changed.as_deref(), Some("win"));
        match &enter.outbound[0].1.kind {
            InputKind::FocusEnter { x, y, norm } => {
                assert!(*norm);
                assert!(*x < 0.02);
                assert!((*y - 0.5).abs() < 0.01);
            }
            other => panic!("unexpected outbound: {other:?}"),
        }

        // 在 win 屏幕内按住 Command 键，再向左滑回 mac。
        let _ = fm.handle_local(
            &layout,
            InputKind::Key {
                code: LogicalKey::Command,
                down: true,
            },
            0.0,
            0.0,
            1,
        );
        let back = fm.handle_local(
            &layout,
            InputKind::MoveRel { dx: -20.0, dy: 0.0 },
            0.0,
            0.0,
            1,
        );
        assert!(back.suppress);
        assert_eq!(fm.focus_id(), "mac");
        assert!(back.warp_home.is_some());
        let (_hx, hy) = back.warp_home.expect("home coords");
        assert!((hy - 540.0).abs() < 2.0);
        // 返回前应先释放 Command 修饰键并发送 FocusLeave。
        assert!(matches!(
            back.outbound[0].1.kind,
            InputKind::Key {
                code: LogicalKey::Command,
                down: false
            }
        ));
        assert!(matches!(back.outbound[1].1.kind, InputKind::FocusLeave));
    }

    #[test]
    fn focus_supports_multi_hop_chain_a_to_b_to_c() {
        let mut layout = LayoutGraph::default();
        layout.set_neighbor("A", Side::Right, "B");
        layout.set_neighbor("B", Side::Right, "C");

        let mut fm = FocusMachine::new("A", ScreenSize::default());
        fm.set_screen("B", ScreenSize::default());
        fm.set_screen("C", ScreenSize::default());

        // A -> B
        let d1 = fm.handle_local(
            &layout,
            InputKind::MoveRel { dx: 5.0, dy: 0.0 },
            1919.0,
            500.0,
            1,
        );
        assert!(d1.suppress);
        assert_eq!(fm.focus_id(), "B");

        // 在 B 上向右跨过 B 的右边缘，直接进入 C（多跳）。
        let d2 = fm.handle_local(
            &layout,
            InputKind::MoveRel {
                dx: 2000.0,
                dy: 0.0,
            },
            0.0,
            0.0,
            1,
        );
        assert!(d2.suppress);
        assert_eq!(fm.focus_id(), "C");
        assert_eq!(d2.focus_changed.as_deref(), Some("C"));
        assert_eq!(d2.outbound[0].0, "B");
        assert!(matches!(d2.outbound[0].1.kind, InputKind::FocusLeave));
        assert_eq!(d2.outbound[1].0, "C");
        assert!(matches!(
            d2.outbound[1].1.kind,
            InputKind::FocusEnter { .. }
        ));
    }
}
