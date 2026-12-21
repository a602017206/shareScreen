/**
 * 唯一允许直接调用 `@tauri-apps/api` 的 IPC 边界层。
 *
 * 在非 Tauri 浏览器预览环境下自动降级为内存模拟数据，便于纯前端开发与测试。
 */

import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import type {
  AppInfo,
  ClusterStatus,
  ConflictPolicy,
  DeviceSummary,
  DisplayInfo,
  FocusSwitchPolicy,
  LayoutMap,
  PlatformStatus,
  RemoteDesktopStatus,
  RemoteFrameUi,
  RemoteInputEvent,
  RemoteQualityPreset,
  Side,
  TransferProgress,
  TransferSettings,
  UiError,
} from './types'

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window
}

/** 将未知异常格式化为面向用户的可读文案。 */
export function formatIpcError(err: unknown): string {
  if (typeof err === 'object' && err !== null && 'message' in err) {
    const candidate = err as Partial<UiError>
    if (typeof candidate.message === 'string' && candidate.message.length > 0) {
      return candidate.message
    }
  }
  if (err instanceof Error) {
    return err.message
  }
  return String(err)
}

let previewLocale = 'zh-CN'
let previewLayout: LayoutMap = {}
let previewPolicy: FocusSwitchPolicy = 'returnHome'
let previewHotkey = 'CommandOrControl+Shift+S'

export async function getAppInfo(): Promise<AppInfo> {
  if (!isTauriRuntime()) {
    return {
      name: '局域网键鼠共享',
      version: '0.4.0',
      platform: 'web-preview',
      locale: previewLocale,
      description: '仅局域网 · 键鼠共享 · 跨机拖拽',
    }
  }
  return invoke<AppInfo>('get_app_info')
}

export async function getPlatformStatus(): Promise<PlatformStatus> {
  if (!isTauriRuntime()) {
    return {
      os: 'Web Preview',
      supported: true,
      inputReady: false,
      dragDropReady: false,
      message: '当前为浏览器预览模式；运行 Tauri 桌面端以查看真实平台能力。',
    }
  }
  return invoke<PlatformStatus>('get_platform_status')
}

export async function getLocale(): Promise<string> {
  if (!isTauriRuntime()) {
    return previewLocale
  }
  return invoke<string>('get_locale')
}

export async function setLocale(locale: string): Promise<string> {
  if (!isTauriRuntime()) {
    previewLocale = locale === 'en' ? 'en' : 'zh-CN'
    return previewLocale
  }
  return invoke<string>('set_locale', { locale })
}

export async function getClusterStatus(): Promise<ClusterStatus> {
  if (!isTauriRuntime()) {
    return {
      selfId: 'preview-self',
      selfName: '预览本机',
      controllerId: 'preview-self',
      epoch: 1,
      focusId: 'preview-self',
      port: 0,
      pairingCode: '',
      pairingActive: false,
      pairingExpiry: 0,
      inputPermission: '',
      inputEnabled: false,
      focusPolicy: previewPolicy,
      claimHotkey: previewHotkey,
    }
  }
  return invoke<ClusterStatus>('get_cluster_status')
}

export async function listDevices(): Promise<DeviceSummary[]> {
  if (!isTauriRuntime()) {
    return [
      {
        deviceId: 'preview-self',
        name: '预览本机',
        host: '127.0.0.1',
        port: 0,
        os: 'web-preview',
        online: true,
        trusted: true,
        connected: true,
        source: 'self',
        fingerprint: '',
        isSelf: true,
      },
    ]
  }
  return invoke<DeviceSummary[]>('list_devices')
}

export async function beginPairing(): Promise<ClusterStatus> {
  if (!isTauriRuntime()) {
    throw { code: 'NOT_IMPLEMENTED', message: '浏览器预览模式不支持配对。' }
  }
  return invoke<ClusterStatus>('begin_pairing')
}

export async function cancelPairing(): Promise<ClusterStatus> {
  if (!isTauriRuntime()) {
    return getClusterStatus()
  }
  return invoke<ClusterStatus>('cancel_pairing')
}

export async function pairWithDevice(deviceId: string, code: string): Promise<void> {
  if (!isTauriRuntime()) {
    throw { code: 'NOT_IMPLEMENTED', message: '浏览器预览模式不支持配对。' }
  }
  await invoke<void>('pair_with_device', { deviceId, code })
}

export async function connectDevice(deviceId: string): Promise<void> {
  if (!isTauriRuntime()) {
    throw { code: 'NOT_IMPLEMENTED', message: '浏览器预览模式不支持连接。' }
  }
  await invoke<void>('connect_device', { deviceId })
}

export async function claimController(): Promise<ClusterStatus> {
  if (!isTauriRuntime()) {
    return getClusterStatus()
  }
  return invoke<ClusterStatus>('claim_controller')
}

export async function handoffController(targetId: string): Promise<ClusterStatus> {
  if (!isTauriRuntime()) {
    throw { code: 'NOT_IMPLEMENTED', message: '浏览器预览模式不支持移交主控。' }
  }
  return invoke<ClusterStatus>('handoff_controller', { targetId })
}

export async function setFocusPolicy(policy: FocusSwitchPolicy): Promise<FocusSwitchPolicy> {
  if (!isTauriRuntime()) {
    previewPolicy = policy
    return policy
  }
  return invoke<FocusSwitchPolicy>('set_focus_policy', { policy })
}

export async function setClaimHotkey(hotkey: string): Promise<string> {
  if (!isTauriRuntime()) {
    previewHotkey = hotkey
    return hotkey
  }
  return invoke<string>('set_claim_hotkey', { hotkey })
}

export async function getLayout(): Promise<LayoutMap> {
  if (!isTauriRuntime()) {
    return structuredClone(previewLayout)
  }
  return invoke<LayoutMap>('get_layout')
}

export async function setLayoutNeighbor(neighborId: string, side: Side): Promise<void> {
  if (!isTauriRuntime()) {
    previewLayout = {
      ...previewLayout,
      'preview-self': { ...(previewLayout['preview-self'] ?? {}), [side]: neighborId },
    }
    return
  }
  await invoke<void>('set_layout_neighbor', { neighborId, side })
}

export async function clearLayout(): Promise<void> {
  if (!isTauriRuntime()) {
    previewLayout = {}
    return
  }
  await invoke<void>('clear_layout')
}

export async function enableInputCapture(): Promise<void> {
  if (!isTauriRuntime()) {
    throw { code: 'NOT_IMPLEMENTED', message: '浏览器预览模式不支持键鼠捕获。' }
  }
  await invoke<void>('enable_input_capture')
}

export async function disableInputCapture(): Promise<void> {
  if (!isTauriRuntime()) {
    return
  }
  await invoke<void>('disable_input_capture')
}

export async function promptInputPermission(): Promise<void> {
  if (!isTauriRuntime()) {
    return
  }
  await invoke<void>('prompt_input_permission')
}

export async function getDisplays(): Promise<DisplayInfo[]> {
  if (!isTauriRuntime()) {
    return [
      {
        id: 0,
        width: 1920,
        height: 1080,
        originX: 0,
        originY: 0,
        scaleFactorMilli: 1000,
        primary: true,
      },
    ]
  }
  return invoke<DisplayInfo[]>('get_displays')
}

/** 订阅后端 `cluster:changed` 事件，返回注销函数。 */
export async function onClusterChanged(handler: () => void): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    return () => {}
  }
  return listen('cluster:changed', () => {
    handler()
  })
}

export async function pickFilesForTransfer(): Promise<string[]> {
  if (!isTauriRuntime()) {
    return []
  }
  return invoke<string[]>('pick_files_for_transfer')
}

export async function pickDownloadDir(): Promise<string | null> {
  if (!isTauriRuntime()) {
    return null
  }
  return invoke<string | null>('pick_download_dir')
}

export async function sendFilesToDevice(deviceId: string, paths: string[]): Promise<number> {
  if (!isTauriRuntime()) {
    throw { code: 'NOT_IMPLEMENTED', message: '浏览器预览模式不支持跨机文件传输。' }
  }
  return invoke<number>('send_files_to_device', { deviceId, paths })
}

export async function listTransfers(): Promise<TransferProgress[]> {
  if (!isTauriRuntime()) {
    return []
  }
  return invoke<TransferProgress[]>('list_transfers')
}

export async function getTransferSettings(): Promise<TransferSettings> {
  if (!isTauriRuntime()) {
    return { downloadDir: '~/Downloads', conflictPolicy: 'rename' }
  }
  return invoke<TransferSettings>('get_transfer_settings')
}

export async function setConflictPolicy(policy: ConflictPolicy): Promise<ConflictPolicy> {
  if (!isTauriRuntime()) {
    return policy
  }
  return invoke<ConflictPolicy>('set_conflict_policy', { policy })
}

export async function revealTransferFile(transferId: string): Promise<void> {
  if (!isTauriRuntime()) {
    return
  }
  await invoke<void>('reveal_transfer_file', { transferId })
}

export async function exportDiagnostics(): Promise<string | null> {
  if (!isTauriRuntime()) {
    return null
  }
  return invoke<string | null>('export_diagnostics')
}

/** 监听操作系统原生拖入窗口的文件路径列表。 */
export async function onNativeFileDrop(handler: (paths: string[]) => void): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    return () => {}
  }
  return getCurrentWebview().onDragDropEvent((event) => {
    if (event.payload.type === 'drop' && event.payload.paths.length > 0) {
      handler(event.payload.paths)
    }
  })
}

export async function pairDirect(host: string, port: number, code: string): Promise<string> {
  if (!isTauriRuntime()) {
    return 'preview-direct'
  }
  return invoke<string>('pair_direct', { host, port, code })
}

export async function getRemoteStatus(): Promise<RemoteDesktopStatus> {
  if (!isTauriRuntime()) {
    return {
      active: false,
      peerId: '',
      peerName: '',
      displayId: 0,
      displays: [],
      width: 0,
      height: 0,
      fps: 0,
      quality: 0,
      preset: 'auto',
      kbps: 0,
      rttMs: 0,
      clipboardSync: true,
    }
  }
  return invoke<RemoteDesktopStatus>('get_remote_status')
}

export async function startRemoteDesktop(
  peerId: string,
  displayId: number | null,
  preset: RemoteQualityPreset,
): Promise<RemoteDesktopStatus> {
  if (!isTauriRuntime()) {
    throw { code: 'NOT_IMPLEMENTED', message: '浏览器预览模式不支持远程桌面推流。' }
  }
  return invoke<RemoteDesktopStatus>('start_remote_desktop', { peerId, displayId, preset })
}

export async function adjustRemoteDesktop(
  displayId: number | null,
  preset: RemoteQualityPreset | null,
): Promise<RemoteDesktopStatus> {
  if (!isTauriRuntime()) {
    return getRemoteStatus()
  }
  return invoke<RemoteDesktopStatus>('adjust_remote_desktop', { displayId, preset })
}

export async function stopRemoteDesktop(): Promise<RemoteDesktopStatus> {
  if (!isTauriRuntime()) {
    return getRemoteStatus()
  }
  return invoke<RemoteDesktopStatus>('stop_remote_desktop')
}

export async function sendRemoteInput(event: RemoteInputEvent): Promise<void> {
  if (!isTauriRuntime()) {
    return
  }
  await invoke<void>('send_remote_input', { event })
}

export async function setClipboardSync(enabled: boolean): Promise<RemoteDesktopStatus> {
  if (!isTauriRuntime()) {
    const st = await getRemoteStatus()
    return { ...st, clipboardSync: enabled }
  }
  return invoke<RemoteDesktopStatus>('set_clipboard_sync', { enabled })
}

export async function hasScreenCapturePermission(): Promise<boolean> {
  if (!isTauriRuntime()) {
    return true
  }
  return invoke<boolean>('has_screen_capture_permission')
}

export async function requestScreenCapturePermission(): Promise<boolean> {
  if (!isTauriRuntime()) {
    return true
  }
  return invoke<boolean>('request_screen_capture_permission')
}

export async function onRemoteFrame(handler: (frame: RemoteFrameUi) => void): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    return () => {}
  }
  return listen<RemoteFrameUi>('remote:frame', (ev) => {
    handler(ev.payload)
  })
}
