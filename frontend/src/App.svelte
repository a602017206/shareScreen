<script lang="ts">
  import { onDestroy, onMount } from 'svelte'
  import { t, setLocale, getLocale, type Locale } from './lib/i18n'
  import {
    GetAppInfo,
    GetPlatformStatus,
    GetLocale,
    SetLocale,
    GetClusterStatus,
    ListDevices,
    BeginPairing,
    CancelPairing,
    PairWithDevice,
    ConnectDevice,
    GetLayout,
    SetLayoutNeighbor,
    ClearLayout,
    EnableInputCapture,
  } from '../wailsjs/go/main/App'
  import { EventsOn, EventsOff } from '../wailsjs/runtime/runtime'

  type Tab = 'overview' | 'devices' | 'layout' | 'settings'

  type Device = {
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

  type ClusterStatus = {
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
  }

  let tab: Tab = 'overview'
  let loading = true
  let locale: Locale = 'zh-CN'
  let tick = 0
  let busy = false
  let errorMsg = ''
  let pairCodeInput = ''
  let selectedId = ''

  let appInfo = {
    name: '',
    version: '',
    platform: '',
    locale: 'zh-CN',
    description: '',
  }

  let platformStatus = {
    os: '',
    supported: false,
    inputReady: false,
    dragDropReady: false,
    message: '',
  }

  let cluster: ClusterStatus = {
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
  }

  let devices: Device[] = []
  let layoutMap: Record<string, Record<string, string>> = {}
  let layoutNeighborId = ''
  let layoutSide = 'right'

  function refresh() {
    tick += 1
  }

  async function loadCluster() {
    try {
      cluster = await GetClusterStatus()
      devices = await ListDevices()
      layoutMap = await GetLayout()
      errorMsg = ''
      refresh()
    } catch (e) {
      errorMsg = String(e)
    }
  }

  async function applyLocale(next: string) {
    locale = setLocale(next)
    try {
      await SetLocale(locale)
    } catch {
      // preview
    }
    refresh()
  }

  async function onBeginPair() {
    busy = true
    try {
      cluster = await BeginPairing()
      errorMsg = ''
      refresh()
    } catch (e) {
      errorMsg = String(e)
    } finally {
      busy = false
    }
  }

  async function onCancelPair() {
    cluster = await CancelPairing()
    refresh()
  }

  async function onPairSelected() {
    if (!selectedId || !pairCodeInput) return
    busy = true
    try {
      await PairWithDevice(selectedId, pairCodeInput.trim())
      pairCodeInput = ''
      await loadCluster()
    } catch (e) {
      errorMsg = String(e)
    } finally {
      busy = false
    }
  }

  async function onConnect(id: string) {
    busy = true
    try {
      await ConnectDevice(id)
      await loadCluster()
    } catch (e) {
      errorMsg = String(e)
    } finally {
      busy = false
    }
  }

  async function onSetLayout() {
    if (!layoutNeighborId) return
    busy = true
    try {
      await SetLayoutNeighbor(layoutNeighborId, layoutSide)
      await loadCluster()
    } catch (e) {
      errorMsg = String(e)
    } finally {
      busy = false
    }
  }

  async function onClearLayout() {
    busy = true
    try {
      await ClearLayout()
      await loadCluster()
    } catch (e) {
      errorMsg = String(e)
    } finally {
      busy = false
    }
  }

  async function onEnableInput() {
    busy = true
    try {
      await EnableInputCapture()
      await loadCluster()
    } catch (e) {
      errorMsg = String(e)
    } finally {
      busy = false
    }
  }

  onMount(async () => {
    try {
      const saved = await GetLocale()
      locale = setLocale(saved || 'zh-CN')
      appInfo = await GetAppInfo()
      platformStatus = await GetPlatformStatus()
      await loadCluster()
      EventsOn('cluster:changed', () => {
        loadCluster()
      })
    } catch {
      locale = setLocale('zh-CN')
      appInfo = {
        name: t('app.name'),
        version: '0.2.0',
        platform: 'web-preview',
        locale,
        description: t('app.tagline'),
      }
      platformStatus = {
        os: 'preview',
        supported: true,
        inputReady: false,
        dragDropReady: false,
        message: t('overview.next_steps_body'),
      }
    } finally {
      loading = false
      refresh()
    }
  })

  onDestroy(() => {
    try {
      EventsOff('cluster:changed')
    } catch {
      // ignore
    }
  })

  $: others = devices.filter((d) => !d.isSelf)
  $: _ = tick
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
      <button class:active={tab === 'overview'} on:click={() => (tab = 'overview')}>{t('nav.overview')}</button>
      <button class:active={tab === 'devices'} on:click={() => (tab = 'devices')}>{t('nav.devices')}</button>
      <button class:active={tab === 'layout'} on:click={() => (tab = 'layout')}>{t('nav.layout')}</button>
      <button class:active={tab === 'settings'} on:click={() => (tab = 'settings')}>{t('nav.settings')}</button>
    </nav>

    <section class="panel">
      {#if tab === 'overview'}
        <h2>{t('overview.title')}</h2>
        <div class="grid">
          <article>
            <h3>{t('overview.platform')}</h3>
            <p class="value">{platformStatus.os}</p>
            <p class="badge" class:ok={platformStatus.supported}>
              {platformStatus.supported ? t('overview.status_supported') : t('overview.status_deferred')}
            </p>
          </article>
          <article>
            <h3>{t('overview.controller')}</h3>
            <p class="value">{cluster.controllerId === cluster.selfId ? t('devices.self') : cluster.controllerId.slice(0, 8)}</p>
            <p class="hint">{t('overview.epoch')}: {cluster.epoch}</p>
          </article>
          <article>
            <h3>{t('overview.cluster')}</h3>
            <p class="value">{devices.length}</p>
            <p class="hint">{t('overview.focus')}: {cluster.focusId === cluster.selfId ? t('devices.self') : cluster.focusId.slice(0, 8)}</p>
          </article>
        </div>
        {#if cluster.inputPermission}
          <p class="error">{cluster.inputPermission}</p>
          <button class="btn primary" disabled={busy} on:click={onEnableInput}>{t('overview.enable_input')}</button>
        {:else}
          <p class="message">{platformStatus.message}</p>
          <button class="btn ghost" disabled={busy} on:click={onEnableInput}>{t('overview.enable_input')}</button>
        {/if}
        <div class="callout">
          <h3>{t('overview.next_steps')}</h3>
          <p>{t('overview.next_steps_body')}</p>
        </div>
      {:else if tab === 'devices'}
        <div class="devices-head">
          <h2>{t('devices.title')}</h2>
          <div class="actions">
            <button class="btn ghost" disabled={busy} on:click={loadCluster}>{t('devices.refresh')}</button>
            {#if cluster.pairingActive}
              <button class="btn ghost" disabled={busy} on:click={onCancelPair}>{t('devices.cancel_pair')}</button>
            {:else}
              <button class="btn primary" disabled={busy} on:click={onBeginPair}>{t('devices.begin_pair')}</button>
            {/if}
          </div>
        </div>

        {#if cluster.pairingActive}
          <div class="pair-banner">
            <div>
              <div class="label">{t('devices.pair_code')}</div>
              <div class="code">{cluster.pairingCode}</div>
              <p class="hint">{t('devices.pairing_hint')}</p>
            </div>
          </div>
        {/if}

        {#if errorMsg}
          <p class="error">{t('devices.error')}: {errorMsg}</p>
        {/if}

        {#if others.length === 0}
          <p class="empty">{t('devices.empty')}</p>
        {:else}
          <ul class="device-list">
            {#each others as d}
              <li class:selected={selectedId === d.deviceId}>
                <button class="device-main" on:click={() => (selectedId = d.deviceId)}>
                  <div class="name">{d.name || d.deviceId}</div>
                  <div class="sub">
                    {d.host}:{d.port}
                    · {d.trusted ? t('devices.trusted') : t('devices.untrusted')}
                    · {d.connected ? t('devices.connected') : d.online ? t('devices.online') : t('devices.offline')}
                    · {t('devices.source')}: {d.source || '-'}
                  </div>
                </button>
                <div class="device-actions">
                  {#if d.trusted && !d.connected}
                    <button class="btn small" disabled={busy} on:click={() => onConnect(d.deviceId)}>{t('devices.connect')}</button>
                  {/if}
                </div>
              </li>
            {/each}
          </ul>

          {#if selectedId}
            <div class="pair-form">
              <label>
                <span>{t('devices.enter_code')}</span>
                <input bind:value={pairCodeInput} maxlength="6" placeholder="123456" />
              </label>
              <button class="btn primary" disabled={busy || pairCodeInput.trim().length < 4} on:click={onPairSelected}>
                {t('devices.pair_action')}
              </button>
            </div>
          {/if}
        {/if}
      {:else if tab === 'layout'}
        <h2>{t('layout.title')}</h2>
        <p class="hint">{t('layout.empty')}</p>
        {#if cluster.inputPermission}
          <p class="error">{cluster.inputPermission}</p>
        {:else}
          <p class="hint">{t('layout.input_ok')}</p>
        {/if}
        <div class="actions" style="margin: 12px 0;">
          <button class="btn primary" disabled={busy} on:click={onEnableInput}>{t('layout.enable_input')}</button>
          <span class="hint">
            {t('overview.focus')}: {cluster.focusId === cluster.selfId ? t('devices.self') : (cluster.focusId || '-').slice(0, 8)}
          </span>
        </div>
        <div class="pair-form">
          <label>
            <span>{t('layout.neighbor')}</span>
            <select bind:value={layoutNeighborId}>
              <option value="">—</option>
              {#each others as d}
                <option value={d.deviceId}>{d.name || d.deviceId}</option>
              {/each}
            </select>
          </label>
          <label>
            <span>{t('layout.side')}</span>
            <select bind:value={layoutSide}>
              <option value="right">{t('layout.side_right')}</option>
              <option value="left">{t('layout.side_left')}</option>
              <option value="up">{t('layout.side_up')}</option>
              <option value="down">{t('layout.side_down')}</option>
            </select>
          </label>
          <button class="btn primary" disabled={busy || !layoutNeighborId} on:click={onSetLayout}>{t('layout.apply')}</button>
          <button class="btn ghost" disabled={busy} on:click={onClearLayout}>{t('layout.clear')}</button>
        </div>
        <h3 style="margin-top:16px;font-size:14px;">{t('layout.current')}</h3>
        <pre class="layout-json">{JSON.stringify(layoutMap, null, 2)}</pre>
      {:else}
        <h2>{t('settings.title')}</h2>
        <label class="field">
          <span>{t('settings.locale')}</span>
          <select value={getLocale()} on:change={(e) => applyLocale(e.currentTarget.value)}>
            <option value="zh-CN">{t('settings.locale_zh')}</option>
            <option value="en">{t('settings.locale_en')}</option>
          </select>
        </label>
        <p class="hint">{t('settings.locale_hint')}</p>
      {/if}
    </section>
  </div>
{/if}

<style>
  .shell {
    min-height: 100vh;
    box-sizing: border-box;
    padding: 28px 32px 40px;
    text-align: left;
    color: #1c2430;
    background:
      radial-gradient(1200px 500px at 10% -10%, rgba(46, 125, 110, 0.18), transparent 55%),
      radial-gradient(900px 420px at 100% 0%, rgba(196, 140, 74, 0.16), transparent 50%),
      linear-gradient(180deg, #f7f4ef 0%, #eef2f5 100%);
  }

  .loading {
    display: grid;
    place-items: center;
    font-size: 15px;
    color: #5b6573;
  }

  .hero {
    display: flex;
    justify-content: space-between;
    gap: 16px;
    align-items: flex-end;
    margin-bottom: 20px;
  }

  .eyebrow {
    margin: 0 0 6px;
    font-size: 13px;
    letter-spacing: 0.04em;
    color: #5f6b7a;
  }

  h1 {
    margin: 0;
    font-size: 30px;
    font-weight: 700;
    letter-spacing: -0.02em;
  }

  .meta {
    display: flex;
    gap: 12px;
    color: #667384;
    font-size: 13px;
  }

  .tabs {
    display: flex;
    gap: 8px;
    margin-bottom: 16px;
  }

  .tabs button {
    border: 1px solid rgba(28, 36, 48, 0.12);
    background: rgba(255, 255, 255, 0.72);
    color: #314055;
    border-radius: 999px;
    padding: 8px 14px;
    cursor: pointer;
    font-size: 13px;
  }

  .tabs button.active {
    background: #1f6f63;
    border-color: #1f6f63;
    color: #fff;
  }

  .panel {
    background: rgba(255, 255, 255, 0.82);
    border: 1px solid rgba(28, 36, 48, 0.08);
    border-radius: 18px;
    padding: 22px 24px;
    backdrop-filter: blur(8px);
  }

  h2 {
    margin: 0 0 16px;
    font-size: 18px;
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 12px;
  }

  article {
    padding: 14px;
    border-radius: 14px;
    background: #f4f7f8;
  }

  article h3 {
    margin: 0 0 8px;
    font-size: 13px;
    color: #667384;
    font-weight: 600;
  }

  .value {
    margin: 0;
    font-size: 16px;
    font-weight: 600;
  }

  .badge {
    display: inline-block;
    margin-top: 10px;
    padding: 4px 8px;
    border-radius: 999px;
    font-size: 12px;
    background: #ebe4d8;
    color: #6a5535;
  }

  .badge.ok {
    background: #d9eee8;
    color: #1b5c51;
  }

  .message,
  .empty,
  .hint {
    color: #5b6573;
    line-height: 1.6;
  }

  .error {
    color: #a33b2b;
  }

  .callout {
    margin-top: 18px;
    padding: 14px 16px;
    border-left: 3px solid #1f6f63;
    background: #f3faf8;
    border-radius: 0 12px 12px 0;
  }

  .callout h3 {
    margin: 0 0 6px;
    font-size: 14px;
  }

  .callout p {
    margin: 0;
    color: #455060;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 8px;
    max-width: 280px;
    font-size: 14px;
  }

  select,
  input {
    height: 36px;
    border-radius: 10px;
    border: 1px solid rgba(28, 36, 48, 0.16);
    padding: 0 10px;
    background: #fff;
  }

  .devices-head {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    align-items: center;
    margin-bottom: 12px;
  }

  .devices-head h2 {
    margin: 0;
  }

  .actions {
    display: flex;
    gap: 8px;
  }

  .btn {
    border: 1px solid rgba(28, 36, 48, 0.14);
    background: #fff;
    border-radius: 10px;
    padding: 8px 12px;
    cursor: pointer;
    font-size: 13px;
  }

  .btn.primary {
    background: #1f6f63;
    border-color: #1f6f63;
    color: #fff;
  }

  .btn.ghost {
    background: rgba(255, 255, 255, 0.7);
  }

  .btn.small {
    padding: 6px 10px;
  }

  .btn:disabled {
    opacity: 0.55;
    cursor: not-allowed;
  }

  .pair-banner {
    margin-bottom: 16px;
    padding: 14px 16px;
    border-radius: 14px;
    background: #1f6f63;
    color: #fff;
  }

  .pair-banner .label {
    font-size: 12px;
    opacity: 0.85;
  }

  .pair-banner .code {
    font-size: 32px;
    letter-spacing: 0.2em;
    font-weight: 700;
    margin: 4px 0 8px;
  }

  .pair-banner .hint {
    color: rgba(255, 255, 255, 0.9);
    margin: 0;
  }

  .device-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .device-list li {
    display: flex;
    gap: 8px;
    align-items: center;
    border: 1px solid rgba(28, 36, 48, 0.1);
    border-radius: 12px;
    padding: 4px;
    background: #f7fafb;
  }

  .device-list li.selected {
    border-color: #1f6f63;
    background: #eef8f5;
  }

  .device-main {
    flex: 1;
    text-align: left;
    border: none;
    background: transparent;
    padding: 10px 12px;
    cursor: pointer;
  }

  .device-main .name {
    font-weight: 600;
  }

  .device-main .sub {
    margin-top: 4px;
    font-size: 12px;
    color: #667384;
  }

  .pair-form {
    margin-top: 16px;
    display: flex;
    gap: 10px;
    align-items: end;
  }

  .pair-form label {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 13px;
  }

  .layout-json {
    margin-top: 8px;
    padding: 12px;
    border-radius: 12px;
    background: #f4f7f8;
    font-size: 12px;
    overflow: auto;
  }

  @media (max-width: 800px) {
    .grid {
      grid-template-columns: 1fr;
    }

    .hero,
    .devices-head,
    .pair-form {
      flex-direction: column;
      align-items: flex-start;
    }
  }
</style>
