<!--
  远程桌面控制页：支持 PC ⇄ PC（Windows / macOS）画面实时渲染、绝对坐标鼠标与键盘透传、
  多显示器切换、自适应码率（ABR）与双向剪贴板同步。
-->
<script lang="ts">
  import { onDestroy, onMount } from 'svelte'
  import { onRemoteFrame } from '../lib/ipc'
  import type {
    DeviceSummary,
    MouseButton,
    RemoteDesktopStatus,
    RemoteFrameUi,
    RemoteInputEvent,
    RemoteQualityPreset,
  } from '../lib/types'

  interface Props {
    t: (key: string) => string
    devices: DeviceSummary[]
    remoteStatus: RemoteDesktopStatus
    selectedPeerId: string
    hasCapturePermission: boolean
    busy: boolean
    errorMsg: string
    onSelectPeer: (peerId: string) => void
    onStart: (peerId: string, displayId: number | null, preset: RemoteQualityPreset) => void
    onAdjust: (displayId: number | null, preset: RemoteQualityPreset | null) => void
    onStop: () => void
    onSendInput: (event: RemoteInputEvent) => void
    onToggleClipboard: (enabled: boolean) => void
    onRequestPermission: () => void
  }

  let {
    t,
    devices,
    remoteStatus,
    selectedPeerId,
    hasCapturePermission,
    busy,
    errorMsg,
    onSelectPeer,
    onStart,
    onAdjust,
    onStop,
    onSendInput,
    onToggleClipboard,
    onRequestPermission,
  }: Props = $props()

  let canvasEl = $state<HTMLCanvasElement | null>(null)
  let stageEl = $state<HTMLDivElement | null>(null)
  let preset = $state<RemoteQualityPreset>('auto')
  let liveStats = $state({ width: 0, height: 0, quality: 0, kbps: 0, rttMs: 0 })
  let lastMoveSentAt = 0
  let rendering = false
  let pendingFrame: RemoteFrameUi | null = null

  let connectedPeers = $derived(devices.filter((d) => !d.isSelf && d.connected))

  $effect(() => {
    if (!selectedPeerId && connectedPeers.length > 0) {
      onSelectPeer(connectedPeers[0].deviceId)
    }
  })

  function mapKeyCode(code: string): string | null {
    if (code.startsWith('Key') && code.length === 4) {
      return code.slice(3)
    }
    if (code.startsWith('Digit') && code.length === 6) {
      return `Num${code.slice(5)}`
    }
    const table: Record<string, string> = {
      Space: 'Space',
      Enter: 'Return',
      NumpadEnter: 'Return',
      Tab: 'Tab',
      Escape: 'Escape',
      Backspace: 'Backspace',
      Delete: 'Delete',
      Insert: 'Insert',
      Home: 'Home',
      End: 'End',
      PageUp: 'PageUp',
      PageDown: 'PageDown',
      ArrowLeft: 'Left',
      ArrowRight: 'Right',
      ArrowUp: 'Up',
      ArrowDown: 'Down',
      ShiftLeft: 'Shift',
      ShiftRight: 'Shift',
      ControlLeft: 'Control',
      ControlRight: 'Control',
      AltLeft: 'Option',
      AltRight: 'Option',
      MetaLeft: 'Command',
      MetaRight: 'Command',
      CapsLock: 'CapsLock',
      Minus: 'Minus',
      Equal: 'Equal',
      BracketLeft: 'LeftBracket',
      BracketRight: 'RightBracket',
      Backslash: 'Backslash',
      Semicolon: 'Semicolon',
      Quote: 'Quote',
      Comma: 'Comma',
      Period: 'Period',
      Slash: 'Slash',
      Backquote: 'Grave',
    }
    if (code in table) return table[code]
    if (/^F([1-9]|1[0-2])$/.test(code)) return code
    return null
  }

  function mapMouseButton(btn: number): MouseButton | null {
    if (btn === 0) return 'Left'
    if (btn === 2) return 'Right'
    if (btn === 1) return 'Middle'
    if (btn === 3) return 'X1'
    if (btn === 4) return 'X2'
    return null
  }

  function normalizedCoords(ev: MouseEvent): { x: number; y: number } | null {
    if (!canvasEl) return null
    const rect = canvasEl.getBoundingClientRect()
    if (rect.width <= 0 || rect.height <= 0) return null
    const nx = Math.max(0, Math.min(1, (ev.clientX - rect.left) / rect.width))
    const ny = Math.max(0, Math.min(1, (ev.clientY - rect.top) / rect.height))
    return {
      x: Math.round(nx * 10000),
      y: Math.round(ny * 10000),
    }
  }

  function handleMouseMove(ev: MouseEvent): void {
    if (!remoteStatus.active) return
    const now = performance.now()
    if (now - lastMoveSentAt < 28) return
    lastMoveSentAt = now
    const coords = normalizedCoords(ev)
    if (!coords) return
    onSendInput({
      MoveAbs: {
        display_id: remoteStatus.displayId,
        norm_x_milli: coords.x,
        norm_y_milli: coords.y,
      },
    })
  }

  function handleMouseButton(ev: MouseEvent, down: boolean): void {
    if (!remoteStatus.active) return
    if (down && canvasEl) {
      canvasEl.focus()
    }
    const button = mapMouseButton(ev.button)
    const coords = normalizedCoords(ev)
    if (!button || !coords) return
    ev.preventDefault()
    onSendInput({
      Button: {
        display_id: remoteStatus.displayId,
        norm_x_milli: coords.x,
        norm_y_milli: coords.y,
        button,
        down,
      },
    })
  }

  function scaleWheelDelta(raw: number): number {
    if (raw === 0) return 0
    const scaled = Math.round(-raw / 20)
    if (scaled !== 0) return scaled
    return raw > 0 ? -1 : 1
  }

  function handleWheel(ev: WheelEvent): void {
    if (!remoteStatus.active) return
    ev.preventDefault()
    onSendInput({
      Wheel: {
        delta_x: scaleWheelDelta(ev.deltaX),
        delta_y: scaleWheelDelta(ev.deltaY),
      },
    })
  }

  function handleKey(ev: KeyboardEvent, down: boolean): void {
    if (!remoteStatus.active) return
    const code = mapKeyCode(ev.code)
    if (!code) return
    ev.preventDefault()
    onSendInput({ Key: { code, down } })
  }

  function toggleFullscreen(): void {
    if (!stageEl) return
    if (document.fullscreenElement) {
      void document.exitFullscreen()
    } else {
      void stageEl.requestFullscreen()
    }
  }

  let unlistenFrame: (() => void) | null = null

  async function drawFrame(frame: RemoteFrameUi): Promise<void> {
    liveStats = {
      width: frame.width,
      height: frame.height,
      quality: frame.quality,
      kbps: frame.kbps,
      rttMs: frame.rttMs,
    }
    if (!canvasEl) return
    const binary = atob(frame.dataBase64)
    const bytes = new Uint8Array(binary.length)
    for (let i = 0; i < binary.length; i += 1) {
      bytes[i] = binary.charCodeAt(i)
    }
    const blob = new Blob([bytes], { type: 'image/jpeg' })
    const bitmap = await createImageBitmap(blob)
    try {
      if (canvasEl && (canvasEl.width !== frame.width || canvasEl.height !== frame.height)) {
        canvasEl.width = frame.width
        canvasEl.height = frame.height
      }
      const ctx = canvasEl?.getContext('2d')
      if (ctx && canvasEl) {
        ctx.drawImage(bitmap, 0, 0, canvasEl.width, canvasEl.height)
      }
    } finally {
      bitmap.close()
    }
  }

  async function renderFrame(frame: RemoteFrameUi): Promise<void> {
    if (rendering) {
      pendingFrame = frame
      return
    }
    rendering = true
    let current: RemoteFrameUi | null = frame
    try {
      while (current) {
        await drawFrame(current)
        current = pendingFrame
        pendingFrame = null
      }
    } finally {
      rendering = false
    }
  }

  onMount(async () => {
    unlistenFrame = await onRemoteFrame((frame) => {
      void renderFrame(frame)
    })
  })

  onDestroy(() => {
    unlistenFrame?.()
  })
</script>

<div class="devices-head">
  <h2>{t('remote.title')}</h2>
  <label class="inline-check">
    <input
      type="checkbox"
      checked={remoteStatus.clipboardSync}
      onchange={(e) => onToggleClipboard((e.currentTarget as HTMLInputElement).checked)}
    />
    <span>{t('remote.clipboard')}</span>
  </label>
</div>

{#if !hasCapturePermission}
  <div class="pair-banner">
    <p class="hint">{t('remote.permission_warn')}</p>
    <button class="btn small" onclick={onRequestPermission}>
      {t('remote.grant_permission')}
    </button>
  </div>
{/if}

{#if errorMsg}
  <p class="error">{t('devices.error')}: {errorMsg}</p>
{/if}

{#if connectedPeers.length === 0 && !remoteStatus.active}
  <p class="empty">{t('remote.no_peer')}</p>
{:else}
  <div class="remote-toolbar">
    <label>
      <span>{t('remote.target')}</span>
      <select
        value={remoteStatus.active ? remoteStatus.peerId : selectedPeerId}
        disabled={remoteStatus.active || busy}
        onchange={(e) => onSelectPeer((e.currentTarget as HTMLSelectElement).value)}
      >
        {#each connectedPeers as d (d.deviceId)}
          <option value={d.deviceId}>{d.name || d.deviceId} ({d.os || 'pc'})</option>
        {/each}
      </select>
    </label>

    <label>
      <span>{t('remote.preset')}</span>
      <select
        value={remoteStatus.active ? remoteStatus.preset : preset}
        disabled={busy}
        onchange={(e) => {
          const val = (e.currentTarget as HTMLSelectElement).value as RemoteQualityPreset
          preset = val
          if (remoteStatus.active) {
            onAdjust(null, val)
          }
        }}
      >
        <option value="auto">{t('remote.preset_auto')}</option>
        <option value="high">{t('remote.preset_high')}</option>
        <option value="balanced">{t('remote.preset_balanced')}</option>
        <option value="low">{t('remote.preset_low')}</option>
      </select>
    </label>

    {#if remoteStatus.active && remoteStatus.displays.length > 1}
      <label>
        <span>{t('remote.display')}</span>
        <select
          value={remoteStatus.displayId}
          onchange={(e) => onAdjust(Number((e.currentTarget as HTMLSelectElement).value), null)}
        >
          {#each remoteStatus.displays as disp (disp.id)}
            <option value={disp.id}>
              #{disp.id} ({disp.width}×{disp.height}){disp.primary ? ' *' : ''}
            </option>
          {/each}
        </select>
      </label>
    {/if}

    <div class="actions">
      {#if remoteStatus.active}
        <button class="btn ghost" onclick={toggleFullscreen}>{t('remote.fullscreen')}</button>
        <button class="btn primary" disabled={busy} onclick={onStop}>{t('remote.stop')}</button>
      {:else}
        <button
          class="btn primary"
          disabled={busy || !selectedPeerId}
          onclick={() => onStart(selectedPeerId, null, preset)}
        >
          {t('remote.start')}
        </button>
      {/if}
    </div>
  </div>

  {#if remoteStatus.active}
    <div class="remote-stats">
      <span>{remoteStatus.peerName}</span>
      <span>{liveStats.width || remoteStatus.width}×{liveStats.height || remoteStatus.height}</span>
      <span>Q{liveStats.quality || remoteStatus.quality}</span>
      <span>{liveStats.kbps || remoteStatus.kbps} kbps</span>
      <span>RTT {liveStats.rttMs || remoteStatus.rttMs} ms</span>
    </div>
  {/if}

  <div class="remote-stage" bind:this={stageEl}>
    {#if remoteStatus.active}
      <canvas
        bind:this={canvasEl}
        tabindex="0"
        onmousemove={handleMouseMove}
        onmousedown={(e) => handleMouseButton(e, true)}
        onmouseup={(e) => handleMouseButton(e, false)}
        oncontextmenu={(e) => e.preventDefault()}
        onwheel={handleWheel}
        onkeydown={(e) => handleKey(e, true)}
        onkeyup={(e) => handleKey(e, false)}
      ></canvas>
    {:else}
      <div class="remote-placeholder">{t('remote.placeholder')}</div>
    {/if}
  </div>
{/if}
