<!--
  设备与配对页：展示局域网发现设备、生成/取消配对码、输入配对码、重连与移交主控。
  仅通过 props 接收状态与回调，不直接访问 IPC。
-->
<script lang="ts">
  import type { ClusterStatus, DeviceSummary } from '../lib/types'

  interface Props {
    t: (key: string) => string
    cluster: ClusterStatus
    devices: DeviceSummary[]
    busy: boolean
    errorMsg: string
    onRefresh: () => void
    onBeginPair: () => void
    onCancelPair: () => void
    onPairDevice: (deviceId: string, code: string) => Promise<boolean>
    onPairDirect: (host: string, port: number, code: string) => Promise<boolean>
    onConnectDevice: (deviceId: string) => void
    onHandoffController: (deviceId: string) => void
    onOpenRemote: (deviceId: string) => void
  }

  let {
    t,
    cluster,
    devices,
    busy,
    errorMsg,
    onRefresh,
    onBeginPair,
    onCancelPair,
    onPairDevice,
    onPairDirect,
    onConnectDevice,
    onHandoffController,
    onOpenRemote,
  }: Props = $props()

  let selectedId = $state('')
  let pairCodeInput = $state('')
  let directHost = $state('')
  let directPort = $state(17890)
  let directCode = $state('')

  let others = $derived(devices.filter((d) => !d.isSelf))
  let isController = $derived(cluster.controllerId === cluster.selfId)

  async function handlePairSubmit(): Promise<void> {
    if (!selectedId || pairCodeInput.trim().length < 4) return
    const ok = await onPairDevice(selectedId, pairCodeInput.trim())
    if (ok) {
      pairCodeInput = ''
    }
  }

  async function handleDirectSubmit(): Promise<void> {
    if (!directHost.trim() || directPort <= 0 || directCode.trim().length < 4) return
    const ok = await onPairDirect(directHost.trim(), Number(directPort), directCode.trim())
    if (ok) {
      directCode = ''
    }
  }
</script>

<div class="devices-head">
  <h2>{t('devices.title')}</h2>
  <div class="actions">
    <button class="btn ghost" disabled={busy} onclick={onRefresh}>{t('devices.refresh')}</button>
    {#if cluster.pairingActive}
      <button class="btn ghost" disabled={busy} onclick={onCancelPair}>
        {t('devices.cancel_pair')}
      </button>
    {:else}
      <button class="btn primary" disabled={busy} onclick={onBeginPair}>
        {t('devices.begin_pair')}
      </button>
    {/if}
  </div>
</div>

{#if cluster.pairingActive}
  <div class="pair-banner">
    <div class="label">{t('devices.pair_code')}</div>
    <div class="code">{cluster.pairingCode}</div>
    <p class="hint">{t('devices.pairing_hint')}</p>
  </div>
{/if}

{#if errorMsg}
  <p class="error">{t('devices.error')}: {errorMsg}</p>
{/if}

{#if others.length === 0}
  <p class="empty">{t('devices.empty')}</p>
{:else}
  <ul class="device-list">
    {#each others as d (d.deviceId)}
      <li class={selectedId === d.deviceId ? 'selected' : ''}>
        <button class="device-main" onclick={() => (selectedId = d.deviceId)}>
          <div class="name">{d.name || d.deviceId}</div>
          <div class="sub">
            {d.host ? `${d.host}:${d.port}` : '-'}
            · {d.trusted ? t('devices.trusted') : t('devices.untrusted')}
            · {d.connected ? t('devices.connected') : d.online ? t('devices.online') : t('devices.offline')}
            · {t('devices.source')}: {d.source || '-'}
          </div>
        </button>
        <div class="device-actions">
          {#if d.trusted && !d.connected}
            <button
              class="btn small"
              disabled={busy}
              onclick={() => onConnectDevice(d.deviceId)}
            >
              {t('devices.connect')}
            </button>
          {/if}
          {#if d.connected}
            <button
              class="btn small"
              disabled={busy}
              onclick={() => onOpenRemote(d.deviceId)}
            >
              {t('devices.remote')}
            </button>
          {/if}
          {#if isController && d.connected && d.deviceId !== cluster.controllerId}
            <button
              class="btn small"
              disabled={busy}
              onclick={() => onHandoffController(d.deviceId)}
            >
              {t('devices.handoff')}
            </button>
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
      <button
        class="btn primary"
        disabled={busy || pairCodeInput.trim().length < 4}
        onclick={() => void handlePairSubmit()}
      >
        {t('devices.pair_action')}
      </button>
    </div>
  {/if}
{/if}

<div class="direct-pair-box">
  <h3>{t('devices.direct_title')}</h3>
  <p class="hint">{t('devices.direct_hint')}</p>
  <div class="direct-pair-form">
    <label>
      <span>{t('devices.direct_host')}</span>
      <input bind:value={directHost} placeholder="100.64.0.2 / mac.ts.net" />
    </label>
    <label class="port-field">
      <span>{t('devices.direct_port')}</span>
      <input type="number" min="1" max="65535" bind:value={directPort} />
    </label>
    <label class="code-field">
      <span>{t('devices.pair_code')}</span>
      <input bind:value={directCode} maxlength="6" placeholder="123456" />
    </label>
    <button
      class="btn primary"
      disabled={busy || !directHost.trim() || directPort <= 0 || directCode.trim().length < 4}
      onclick={() => void handleDirectSubmit()}
    >
      {t('devices.direct_action')}
    </button>
  </div>
</div>
