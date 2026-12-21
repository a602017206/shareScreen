<!--
  概览页：展示当前平台能力、主控/焦点状态、热切换夺取主控与权限引导。
  仅通过 props 接收状态与回调，不直接访问 IPC。
-->
<script lang="ts">
  import type { ClusterStatus, PlatformStatus } from '../lib/types'

  interface Props {
    t: (key: string) => string
    platformStatus: PlatformStatus
    cluster: ClusterStatus
    deviceCount: number
    busy: boolean
    onEnableInput: () => void
    onDisableInput: () => void
    onPromptPermission: () => void
    onClaimController: () => void
  }

  let {
    t,
    platformStatus,
    cluster,
    deviceCount,
    busy,
    onEnableInput,
    onDisableInput,
    onPromptPermission,
    onClaimController,
  }: Props = $props()

  let isController = $derived(cluster.controllerId === cluster.selfId)
  let controllerLabel = $derived(isController ? t('devices.self') : cluster.controllerId.slice(0, 8))
  let focusLabel = $derived(
    cluster.focusId === cluster.selfId ? t('devices.self') : cluster.focusId.slice(0, 8),
  )
</script>

<h2>{t('overview.title')}</h2>
<div class="grid">
  <article>
    <h3>{t('overview.platform')}</h3>
    <p class="value">{platformStatus.os}</p>
    <p class={platformStatus.supported ? 'badge ok' : 'badge'}>
      {platformStatus.supported ? t('overview.status_supported') : t('overview.status_deferred')}
    </p>
  </article>
  <article>
    <h3>{t('overview.controller')}</h3>
    <p class="value">{controllerLabel}</p>
    <p class="hint">{t('overview.epoch')}: {cluster.epoch}</p>
  </article>
  <article>
    <h3>{t('overview.cluster')}</h3>
    <p class="value">{deviceCount}</p>
    <p class="hint">{t('overview.focus')}: {focusLabel}</p>
  </article>
</div>

{#if cluster.inputPermission}
  <p class="error">{cluster.inputPermission}</p>
  <div class="actions">
    <button class="btn primary" disabled={busy} onclick={onPromptPermission}>
      {t('layout.prompt_permission')}
    </button>
    <button class="btn ghost" disabled={busy} onclick={onEnableInput}>
      {t('overview.enable_input')}
    </button>
  </div>
{:else}
  <p class="message">{platformStatus.message}</p>
  <div class="actions">
    {#if cluster.inputEnabled}
      <button class="btn ghost" disabled={busy} onclick={onDisableInput}>
        {t('layout.disable_input')}
      </button>
      <span class="badge ok">{t('layout.input_active')}</span>
    {:else}
      <button class="btn primary" disabled={busy} onclick={onEnableInput}>
        {t('overview.enable_input')}
      </button>
    {/if}

    {#if isController}
      <span class="badge ok">{t('overview.is_controller')}</span>
    {:else}
      <button class="btn primary" disabled={busy} onclick={onClaimController}>
        {t('overview.claim_controller')}
      </button>
    {/if}
  </div>
{/if}

<div class="callout">
  <h3>{t('overview.next_steps')}</h3>
  <p>{t('overview.next_steps_body')}</p>
</div>
