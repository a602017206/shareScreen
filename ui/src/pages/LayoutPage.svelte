<!--
  屏幕布局页：配置邻居设备方向、可视化展示三机及多机邻接拓扑、本机显示器与捕获启停。
  仅通过 props 接收状态与回调，不直接访问 IPC。
-->
<script lang="ts">
  import type { ClusterStatus, DeviceSummary, DisplayInfo, LayoutMap, Side } from '../lib/types'

  interface Props {
    t: (key: string) => string
    cluster: ClusterStatus
    devices: DeviceSummary[]
    displays: DisplayInfo[]
    layoutMap: LayoutMap
    busy: boolean
    errorMsg: string
    onSetLayout: (neighborId: string, side: Side) => void
    onClearLayout: () => void
    onEnableInput: () => void
    onDisableInput: () => void
    onPromptPermission: () => void
  }

  let {
    t,
    cluster,
    devices,
    displays,
    layoutMap,
    busy,
    errorMsg,
    onSetLayout,
    onClearLayout,
    onEnableInput,
    onDisableInput,
    onPromptPermission,
  }: Props = $props()

  let neighborId = $state('')
  let side = $state<Side>('right')

  let others = $derived(devices.filter((d) => !d.isSelf))
  let focusLabel = $derived(
    cluster.focusId === cluster.selfId ? t('devices.self') : (cluster.focusId || '-').slice(0, 8),
  )

  function deviceName(id: string | undefined): string {
    if (!id) return t('layout.unassigned')
    if (id === cluster.selfId) return `${cluster.selfName || t('devices.self')} (${t('devices.self')})`
    const found = devices.find((d) => d.deviceId === id)
    return found ? found.name || id.slice(0, 8) : id.slice(0, 8)
  }

  let selfEdges = $derived(layoutMap[cluster.selfId] ?? {})
  let allNodes = $derived(Object.entries(layoutMap))

  function handleApply() {
    if (!neighborId) return
    onSetLayout(neighborId, side)
  }
</script>

<h2>{t('layout.title')}</h2>
<p class="hint">{t('layout.empty')}</p>

{#if displays.length > 0}
  <p class="hint">
    {t('layout.displays')}:
    {displays.map((d) => `${d.width}×${d.height}${d.primary ? '*' : ''}`).join(', ')}
  </p>
{/if}

{#if cluster.inputPermission}
  <p class="error">{cluster.inputPermission}</p>
  <button class="btn ghost" disabled={busy} onclick={onPromptPermission}>
    {t('layout.prompt_permission')}
  </button>
{:else}
  <p class="hint">{cluster.inputEnabled ? t('layout.input_active') : t('layout.input_ok')}</p>
{/if}

{#if errorMsg}
  <p class="error">{t('devices.error')}: {errorMsg}</p>
{/if}

<div class="actions row-gap">
  {#if cluster.inputEnabled}
    <button class="btn ghost" disabled={busy} onclick={onDisableInput}>
      {t('layout.disable_input')}
    </button>
  {:else}
    <button class="btn primary" disabled={busy} onclick={onEnableInput}>
      {t('layout.enable_input')}
    </button>
  {/if}
  <span class="hint">{t('overview.focus')}: {focusLabel}</span>
</div>

<div class="pair-form">
  <label>
    <span>{t('layout.neighbor')}</span>
    <select bind:value={neighborId}>
      <option value="">—</option>
      {#each others as d (d.deviceId)}
        <option value={d.deviceId}>{d.name || d.deviceId}</option>
      {/each}
    </select>
  </label>
  <label>
    <span>{t('layout.side')}</span>
    <select bind:value={side}>
      <option value="right">{t('layout.side_right')}</option>
      <option value="left">{t('layout.side_left')}</option>
      <option value="up">{t('layout.side_up')}</option>
      <option value="down">{t('layout.side_down')}</option>
    </select>
  </label>
  <button class="btn primary" disabled={busy || !neighborId} onclick={handleApply}>
    {t('layout.apply')}
  </button>
  <button class="btn ghost" disabled={busy} onclick={onClearLayout}>
    {t('layout.clear')}
  </button>
</div>

<h3 class="sub-heading">{t('layout.topology')}</h3>
<div class="topology-cross">
  <div class="topo-cell topo-up">
    <span class="topo-dir">{t('layout.side_up')}</span>
    <strong>{deviceName(selfEdges.up)}</strong>
  </div>
  <div class="topo-cell topo-left">
    <span class="topo-dir">{t('layout.side_left')}</span>
    <strong>{deviceName(selfEdges.left)}</strong>
  </div>
  <div class={cluster.focusId === cluster.selfId ? 'topo-cell topo-center focused' : 'topo-cell topo-center'}>
    <span class="topo-dir">{t('devices.self')}</span>
    <strong>{cluster.selfName || t('devices.self')}</strong>
  </div>
  <div class="topo-cell topo-right">
    <span class="topo-dir">{t('layout.side_right')}</span>
    <strong>{deviceName(selfEdges.right)}</strong>
  </div>
  <div class="topo-cell topo-down">
    <span class="topo-dir">{t('layout.side_down')}</span>
    <strong>{deviceName(selfEdges.down)}</strong>
  </div>
</div>

{#if allNodes.length > 0}
  <h3 class="sub-heading">{t('layout.current')}</h3>
  <ul class="topo-list">
    {#each allNodes as [id, sides] (id)}
      <li>
        <strong>{deviceName(id)}</strong>
        <span class="hint">
          {#if sides.left}← {deviceName(sides.left)} {/if}
          {#if sides.right}→ {deviceName(sides.right)} {/if}
          {#if sides.up}↑ {deviceName(sides.up)} {/if}
          {#if sides.down}↓ {deviceName(sides.down)} {/if}
        </span>
      </li>
    {/each}
  </ul>
{/if}
