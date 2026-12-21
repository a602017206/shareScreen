/**
 * 与 Rust `sharescreen-proto` 对齐的前端契约类型。
 */

export type Locale = 'zh-CN' | 'en'

export type Tab = 'overview' | 'devices' | 'layout' | 'transfers' | 'settings'

export type ConflictPolicy = 'rename' | 'overwrite' | 'skip'

export type TransferDirection = 'send' | 'receive'

export type TransferState = 'pending' | 'inProgress' | 'completed' | 'failed' | 'cancelled'

export interface TransferProgress {
  transferId: string
  direction: TransferDirection
  peerId: string
  fileName: string
  totalBytes: number
  transferredBytes: number
  status: TransferState
  savedPath: string
  error: string
}

export interface TransferSettings {
  downloadDir: string
  conflictPolicy: ConflictPolicy
}

export type Side = 'left' | 'right' | 'up' | 'down'

export type FocusSwitchPolicy = 'keepFocus' | 'returnHome'

export type LayoutMap = Record<string, Partial<Record<Side, string>>>

export interface AppInfo {
  name: string
  version: string
  platform: string
  locale: string
  description: string
}

export interface PlatformStatus {
  os: string
  supported: boolean
  inputReady: boolean
  dragDropReady: boolean
  message: string
}

export interface ClusterStatus {
  selfId: string
  selfName: string
  controllerId: string
  epoch: number
  focusId: string
  port: number
  pairingCode: string
  pairingActive: boolean
  pairingExpiry: number
  inputPermission: string
  inputEnabled: boolean
  focusPolicy: FocusSwitchPolicy
  claimHotkey: string
}

export interface DeviceSummary {
  deviceId: string
  name: string
  host: string
  port: number
  os: string
  online: boolean
  trusted: boolean
  connected: boolean
  source: string
  fingerprint: string
  isSelf: boolean
}

export interface DisplayInfo {
  id: number
  width: number
  height: number
  originX: number
  originY: number
  scaleFactorMilli: number
  primary: boolean
}

export interface UiError {
  code: string
  message: string
}
