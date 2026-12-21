<!--
  应用根组件：管理标签导航、全局快照拉取与 `cluster:changed` 事件订阅。
  所有后端调用均经由 `lib/ipc.ts` 边界层完成。
-->
<script lang="ts">
  import { onMount } from 'svelte'
  import { normalizeLocale, translate } from './lib/i18n'
  import {
    adjustRemoteDesktop,
    beginPairing,
    cancelPairing,
    claimController,
    clearLayout,
    connectDevice,
    disableInputCapture,
    enableInputCapture,
    exportDiagnostics,
    formatIpcError,
    getAppInfo,
    getClusterStatus,
    getDisplays,
    getLayout,
    getLocale,
    getPlatformStatus,
    getRemoteStatus,
    getTransferSettings,
    handoffController,
    hasScreenCapturePermission,
    listDevices,
    listTransfers,
    onClusterChanged,
    onNativeFileDrop,
    pairDirect,
    pairWithDevice,
    pickDownloadDir,
    pickFilesForTransfer,
    promptInputPermission,
    requestScreenCapturePermission,
    revealTransferFile,
    sendFilesToDevice,
    sendRemoteInput,
    setClaimHotkey,
    setClipboardSync,
    setConflictPolicy,
    setFocusPolicy,
    setLayoutNeighbor,
    setLocale,
    startRemoteDesktop,
    stopRemoteDesktop,
  } from './lib/ipc'
  import type {
    AppInfo,
    ClusterStatus,
    ConflictPolicy,
    DeviceSummary,
    DisplayInfo,
    FocusSwitchPolicy,
    LayoutMap,
    Locale,
    PlatformStatus,
    RemoteDesktopStatus,
    RemoteInputEvent,
    RemoteQualityPreset,
    Side,
    Tab,
    TransferProgress,
    TransferSettings,
  } from './lib/types'
  import OverviewPage from './pages/OverviewPage.svelte'
  import DevicesPage from './pages/DevicesPage.svelte'
  import LayoutPage from './pages/LayoutPage.svelte'
  import TransfersPage from './pages/TransfersPage.svelte'
  import RemoteDesktopPage from './pages/RemoteDesktopPage.svelte'
  import SettingsPage from './pages/SettingsPage.svelte'

  let tab = $state<Tab>('overview')
  let loading = $state(true)
  let busy = $state(false)
  let locale = $state<Locale>('zh-CN')
  let errorMsg = $state('')

  let appInfo = $state<AppInfo>({
    name: '',
    version: '0.4.0',
    platform: '',
    locale: 'zh-CN',
    description: '',
  })

  let platformStatus = $state<PlatformStatus>({
    os: '',
    supported: false,
    inputReady: false,
    dragDropReady: false,
    message: '',
  })

  let cluster = $state<ClusterStatus>({
    selfId: '',
    selfName: '',
    controllerId: '',
    epoch: 0,
    focusId: '',
    port: 0,
    pairingCode: '',
    pairingActive: false,
    pairingExpiry: 0,
    inputPermission: '',
    inputEnabled: false,
    focusPolicy: 'returnHome',
    claimHotkey: 'CommandOrControl+Shift+S',
  })

  let devices = $state<DeviceSummary[]>([])
  let displays = $state<DisplayInfo[]>([])
  let layoutMap = $state<LayoutMap>({})
  let transfers = $state<TransferProgress[]>([])
  let transferSettings = $state<TransferSettings>({
    downloadDir: '',
    conflictPolicy: 'rename',
  })
  let transferTargetId = $state('')
  let diagSavedPath = $state('')
  let remotePeerId = $state('')
  let hasCapturePermission = $state(true)
  let remoteStatus = $state<RemoteDesktopStatus>({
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
  })

  const t = (key: string): string => translate(locale, key)

  async function refreshCluster(): Promise<void> {
    try {
      const [
        nextCluster,
        nextDevices,
        nextLayout,
        nextTransfers,
        nextTxSettings,
        nextRemote,
        nextCapPerm,
      ] = await Promise.all([
        getClusterStatus(),
        listDevices(),
        getLayout(),
        listTransfers(),
        getTransferSettings(),
        getRemoteStatus(),
        hasScreenCapturePermission(),
      ])
      cluster = nextCluster
      devices = nextDevices
      layoutMap = nextLayout
      transfers = nextTransfers
      transferSettings = nextTxSettings
      remoteStatus = nextRemote
      hasCapturePermission = nextCapPerm
      if (!transferTargetId) {
        const firstConnected = nextDevices.find((d) => !d.isSelf && d.connected)
        if (firstConnected) {
          transferTargetId = firstConnected.deviceId
        }
      }
      errorMsg = ''
    } catch (err) {
      errorMsg = formatIpcError(err)
    }
  }

  async function handleChangeLocale(next: string): Promise<void> {
    const normalized = normalizeLocale(next)
    locale = normalized
    try {
      const saved = await setLocale(normalized)
      locale = normalizeLocale(saved)
    } catch (err) {
      errorMsg = formatIpcError(err)
    }
  }

  async function handleBeginPair(): Promise<void> {
    busy = true
    try {
      cluster = await beginPairing()
      errorMsg = ''
    } catch (err) {
      errorMsg = formatIpcError(err)
    } finally {
      busy = false
    }
  }

  async function handleCancelPair(): Promise<void> {
    busy = true
    try {
      cluster = await cancelPairing()
      errorMsg = ''
    } catch (err) {
      errorMsg = formatIpcError(err)
    } finally {
      busy = false
    }
  }

  async function handlePairDevice(deviceId: string, code: string): Promise<boolean> {
    busy = true
    try {
      await pairWithDevice(deviceId, code)
      await refreshCluster()
      return true
    } catch (err) {
      errorMsg = formatIpcError(err)
      return false
    } finally {
      busy = false
    }
  }

  async function handleConnectDevice(deviceId: string): Promise<void> {
    busy = true
    try {
      await connectDevice(deviceId)
      await refreshCluster()
    } catch (err) {
      errorMsg = formatIpcError(err)
    } finally {
      busy = false
    }
  }

  async function handlePairDirect(host: string, port: number, code: string): Promise<boolean> {
    busy = true
    try {
      await pairDirect(host, port, code)
      await refreshCluster()
      return true
    } catch (err) {
      errorMsg = formatIpcError(err)
      return false
    } finally {
      busy = false
    }
  }

  async function handleStartRemote(
    peerId: string,
    displayId: number | null,
    preset: RemoteQualityPreset,
  ): Promise<void> {
    busy = true
    try {
      remoteStatus = await startRemoteDesktop(peerId, displayId, preset)
      errorMsg = ''
    } catch (err) {
      errorMsg = formatIpcError(err)
    } finally {
      busy = false
    }
  }

  async function handleAdjustRemote(
    displayId: number | null,
    preset: RemoteQualityPreset | null,
  ): Promise<void> {
    try {
      remoteStatus = await adjustRemoteDesktop(displayId, preset)
      errorMsg = ''
    } catch (err) {
      errorMsg = formatIpcError(err)
    }
  }

  async function handleStopRemote(): Promise<void> {
    busy = true
    try {
      remoteStatus = await stopRemoteDesktop()
      errorMsg = ''
    } catch (err) {
      errorMsg = formatIpcError(err)
    } finally {
      busy = false
    }
  }

  async function handleSendRemoteInput(event: RemoteInputEvent): Promise<void> {
    try {
      await sendRemoteInput(event)
    } catch {
      // Ignore transient input drop during disconnect
    }
  }

  async function handleToggleClipboard(enabled: boolean): Promise<void> {
    try {
      remoteStatus = await setClipboardSync(enabled)
    } catch (err) {
      errorMsg = formatIpcError(err)
    }
  }

  async function handleRequestCapturePermission(): Promise<void> {
    hasCapturePermission = await requestScreenCapturePermission()
  }

  async function handleSetLayout(neighborId: string, side: Side): Promise<void> {
    busy = true
    try {
      await setLayoutNeighbor(neighborId, side)
      await refreshCluster()
    } catch (err) {
      errorMsg = formatIpcError(err)
    } finally {
      busy = false
    }
  }

  async function handleClearLayout(): Promise<void> {
    busy = true
    try {
      await clearLayout()
      await refreshCluster()
    } catch (err) {
      errorMsg = formatIpcError(err)
    } finally {
      busy = false
    }
  }

  async function handleEnableInput(): Promise<void> {
    busy = true
    try {
      await enableInputCapture()
      await refreshCluster()
    } catch (err) {
      errorMsg = formatIpcError(err)
    } finally {
      busy = false
    }
  }

  async function handleDisableInput(): Promise<void> {
    busy = true
    try {
      await disableInputCapture()
      await refreshCluster()
    } catch (err) {
      errorMsg = formatIpcError(err)
    } finally {
      busy = false
    }
  }

  async function handlePromptPermission(): Promise<void> {
    try {
      await promptInputPermission()
    } catch (err) {
      errorMsg = formatIpcError(err)
    }
  }

  async function handleClaimController(): Promise<void> {
    busy = true
    try {
      cluster = await claimController()
      errorMsg = ''
    } catch (err) {
      errorMsg = formatIpcError(err)
    } finally {
      busy = false
    }
  }

  async function handleHandoffController(targetId: string): Promise<void> {
    busy = true
    try {
      cluster = await handoffController(targetId)
      errorMsg = ''
    } catch (err) {
      errorMsg = formatIpcError(err)
    } finally {
      busy = false
    }
  }

  async function handleChangeFocusPolicy(next: FocusSwitchPolicy): Promise<void> {
    busy = true
    try {
      await setFocusPolicy(next)
      await refreshCluster()
    } catch (err) {
      errorMsg = formatIpcError(err)
    } finally {
      busy = false
    }
  }

  async function handleSaveHotkey(next: string): Promise<void> {
    busy = true
    try {
      await setClaimHotkey(next)
      await refreshCluster()
    } catch (err) {
      errorMsg = formatIpcError(err)
    } finally {
      busy = false
    }
  }

  async function handleSendPaths(paths: string[]): Promise<void> {
    if (paths.length === 0) return
    const target =
      transferTargetId || devices.find((d) => !d.isSelf && d.connected)?.deviceId || ''
    if (!target) {
      errorMsg = t('devices.empty')
      return
    }
    busy = true
    try {
      await sendFilesToDevice(target, paths)
      tab = 'transfers'
      await refreshCluster()
    } catch (err) {
      errorMsg = formatIpcError(err)
    } finally {
      busy = false
    }
  }

  async function handlePickAndSend(): Promise<void> {
    const paths = await pickFilesForTransfer()
    await handleSendPaths(paths)
  }

  async function handlePickDownloadDir(): Promise<void> {
    try {
      const next = await pickDownloadDir()
      if (next !== null) {
        await refreshCluster()
      }
    } catch (err) {
      errorMsg = formatIpcError(err)
    }
  }

  async function handleChangeConflictPolicy(policy: ConflictPolicy): Promise<void> {
    busy = true
    try {
      await setConflictPolicy(policy)
      await refreshCluster()
    } catch (err) {
      errorMsg = formatIpcError(err)
    } finally {
      busy = false
    }
  }

  async function handleRevealFile(transferId: string): Promise<void> {
    try {
      await revealTransferFile(transferId)
    } catch (err) {
      errorMsg = formatIpcError(err)
    }
  }

  async function handleExportDiagnostics(): Promise<void> {
    busy = true
    try {
      const saved = await exportDiagnostics()
      if (saved) {
        diagSavedPath = saved
      }
      errorMsg = ''
    } catch (err) {
      errorMsg = formatIpcError(err)
    } finally {
      busy = false
    }
  }

  onMount(() => {
    let disposed = false
    let unlisten: (() => void) | null = null
    let unlistenDrop: (() => void) | null = null

    async function bootstrap(): Promise<void> {
      try {
        const [savedLocale, nextAppInfo, nextPlatform, nextDisplays] = await Promise.all([
          getLocale(),
          getAppInfo(),
          getPlatformStatus(),
          getDisplays(),
        ])
        if (disposed) return
        locale = normalizeLocale(savedLocale)
        appInfo = nextAppInfo
        platformStatus = nextPlatform
        displays = nextDisplays
        await refreshCluster()
        const [stop, stopDrop] = await Promise.all([
          onClusterChanged(() => {
            void refreshCluster()
          }),
          onNativeFileDrop((paths) => {
            void handleSendPaths(paths)
          }),
        ])
        if (disposed) {
          stop()
          stopDrop()
        } else {
          unlisten = stop
          unlistenDrop = stopDrop
        }
      } catch (err) {
        if (!disposed) {
          errorMsg = formatIpcError(err)
        }
      } finally {
        if (!disposed) {
          loading = false
        }
      }
    }

    void bootstrap()

    return () => {
      disposed = true
      unlisten?.()
      unlistenDrop?.()
    }
  })
</script>

{#if loading}
  <div class="shell loading">{t('common.loading')}</div>
{:else}
  <div class="shell">
    <header class="hero">
      <div>
        <p class="eyebrow">{t('app.tagline')}</p>
        <h1>{appInfo.name || t('app.name')}</h1>
      </div>
      <div class="meta">
        <span>{t('app.version_label')} {appInfo.version}</span>
        <span>{appInfo.platform}</span>
        {#if cluster.port}
          <span>:{cluster.port}</span>
        {/if}
      </div>
    </header>

    <nav class="tabs">
      <button class={tab === 'overview' ? 'active' : ''} onclick={() => (tab = 'overview')}>
        {t('nav.overview')}
      </button>
      <button class={tab === 'devices' ? 'active' : ''} onclick={() => (tab = 'devices')}>
        {t('nav.devices')}
      </button>
      <button class={tab === 'layout' ? 'active' : ''} onclick={() => (tab = 'layout')}>
        {t('nav.layout')}
      </button>
      <button class={tab === 'transfers' ? 'active' : ''} onclick={() => (tab = 'transfers')}>
        {t('nav.transfers')}
      </button>
      <button class={tab === 'remote' ? 'active' : ''} onclick={() => (tab = 'remote')}>
        {t('nav.remote')}
      </button>
      <button class={tab === 'settings' ? 'active' : ''} onclick={() => (tab = 'settings')}>
        {t('nav.settings')}
      </button>
    </nav>

    <section class="panel">
      {#if tab === 'overview'}
        <OverviewPage
          {t}
          {platformStatus}
          {cluster}
          deviceCount={devices.length}
          {busy}
          onEnableInput={() => void handleEnableInput()}
          onDisableInput={() => void handleDisableInput()}
          onPromptPermission={() => void handlePromptPermission()}
          onClaimController={() => void handleClaimController()}
        />
      {:else if tab === 'devices'}
        <DevicesPage
          {t}
          {cluster}
          {devices}
          {busy}
          {errorMsg}
          onRefresh={() => void refreshCluster()}
          onBeginPair={() => void handleBeginPair()}
          onCancelPair={() => void handleCancelPair()}
          onPairDevice={handlePairDevice}
          onPairDirect={handlePairDirect}
          onConnectDevice={(id) => void handleConnectDevice(id)}
          onHandoffController={(id) => void handleHandoffController(id)}
          onOpenRemote={(id) => {
            remotePeerId = id
            tab = 'remote'
          }}
        />
      {:else if tab === 'layout'}
        <LayoutPage
          {t}
          {cluster}
          {devices}
          {displays}
          {layoutMap}
          {busy}
          {errorMsg}
          onSetLayout={(id, side) => void handleSetLayout(id, side)}
          onClearLayout={() => void handleClearLayout()}
          onEnableInput={() => void handleEnableInput()}
          onDisableInput={() => void handleDisableInput()}
          onPromptPermission={() => void handlePromptPermission()}
        />
      {:else if tab === 'transfers'}
        <TransfersPage
          {t}
          {devices}
          {transfers}
          settings={transferSettings}
          selectedTargetId={transferTargetId}
          {busy}
          {errorMsg}
          onSelectTarget={(id) => (transferTargetId = id)}
          onPickAndSend={() => void handlePickAndSend()}
          onPickDownloadDir={() => void handlePickDownloadDir()}
          onChangeConflictPolicy={(policy) => void handleChangeConflictPolicy(policy)}
          onRevealFile={(id) => void handleRevealFile(id)}
        />
      {:else if tab === 'remote'}
        <RemoteDesktopPage
          {t}
          {devices}
          {remoteStatus}
          selectedPeerId={remotePeerId}
          {hasCapturePermission}
          {busy}
          {errorMsg}
          onSelectPeer={(id) => (remotePeerId = id)}
          onStart={(id, disp, preset) => void handleStartRemote(id, disp, preset)}
          onAdjust={(disp, preset) => void handleAdjustRemote(disp, preset)}
          onStop={() => void handleStopRemote()}
          onSendInput={(ev) => void handleSendRemoteInput(ev)}
          onToggleClipboard={(enabled) => void handleToggleClipboard(enabled)}
          onRequestPermission={() => void handleRequestCapturePermission()}
        />
      {:else}
        <SettingsPage
          {t}
          {locale}
          focusPolicy={cluster.focusPolicy}
          claimHotkey={cluster.claimHotkey}
          {busy}
          {errorMsg}
          {diagSavedPath}
          onChangeLocale={(next) => void handleChangeLocale(next)}
          onChangeFocusPolicy={(next) => void handleChangeFocusPolicy(next)}
          onSaveHotkey={(next) => void handleSaveHotkey(next)}
          onExportDiagnostics={() => void handleExportDiagnostics()}
        />
      {/if}
    </section>
  </div>
{/if}
