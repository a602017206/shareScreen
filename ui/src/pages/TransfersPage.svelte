<!--
  跨机文件传输页：支持本地拖拽/选择文件发送、查看实时进度条、打开落盘位置与配置目录/冲突策略。
  仅通过 props 接收状态与回调，不直接访问 IPC。
-->
<script lang="ts">
  import type {
    ConflictPolicy,
    DeviceSummary,
    TransferProgress,
    TransferSettings,
  } from '../lib/types'

  interface Props {
    t: (key: string) => string
    devices: DeviceSummary[]
    transfers: TransferProgress[]
    settings: TransferSettings
    selectedTargetId: string
    busy: boolean
    errorMsg: string
    onSelectTarget: (deviceId: string) => void
    onPickAndSend: () => void
    onPickDownloadDir: () => void
    onChangeConflictPolicy: (policy: ConflictPolicy) => void
    onRevealFile: (transferId: string) => void
  }

  let {
    t,
    devices,
    transfers,
    settings,
    selectedTargetId,
    busy,
    errorMsg,
    onSelectTarget,
    onPickAndSend,
    onPickDownloadDir,
    onChangeConflictPolicy,
    onRevealFile,
  }: Props = $props()

  let connectedPeers = $derived(devices.filter((d) => !d.isSelf && d.connected))

  function formatBytes(bytes: number): string {
    if (bytes < 1024) return `${bytes} B`
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
  }

  function percent(item: TransferProgress): number {
    if (item.totalBytes <= 0) return item.status === 'completed' ? 100 : 0
    return Math.min(100, Math.round((item.transferredBytes / item.totalBytes) * 100))
  }
</script>

<h2>{t('transfers.title')}</h2>
<p class="hint">{t('transfers.hint')}</p>

{#if errorMsg}
  <p class="error">{t('devices.error')}: {errorMsg}</p>
{/if}

<div class="pair-form">
  <label>
    <span>{t('transfers.target')}</span>
    <select
      value={selectedTargetId}
      onchange={(e) => onSelectTarget((e.currentTarget as HTMLSelectElement).value)}
    >
      <option value="">—</option>
      {#each connectedPeers as d (d.deviceId)}
        <option value={d.deviceId}>{d.name || d.deviceId}</option>
      {/each}
    </select>
  </label>
  <button class="btn primary" disabled={busy || !selectedTargetId} onclick={onPickAndSend}>
    {t('transfers.pick_and_send')}
  </button>
</div>

<div class="drop-zone">
  <p class="hint">{t('transfers.drop_zone')}</p>
</div>

<div class="pair-form">
  <label>
    <span>{t('transfers.download_dir')}</span>
    <input value={settings.downloadDir} readonly />
  </label>
  <button class="btn ghost" disabled={busy} onclick={onPickDownloadDir}>
    {t('transfers.choose_dir')}
  </button>
  <label>
    <span>{t('transfers.conflict_policy')}</span>
    <select
      value={settings.conflictPolicy}
      disabled={busy}
      onchange={(e) =>
        onChangeConflictPolicy((e.currentTarget as HTMLSelectElement).value as ConflictPolicy)}
    >
      <option value="rename">{t('transfers.conflict_rename')}</option>
      <option value="overwrite">{t('transfers.conflict_overwrite')}</option>
      <option value="skip">{t('transfers.conflict_skip')}</option>
    </select>
  </label>
</div>

{#if transfers.length === 0}
  <p class="empty" style="margin-top: 16px;">{t('transfers.empty')}</p>
{:else}
  <ul class="transfer-list">
    {#each transfers as item (item.transferId)}
      <li>
        <div class="transfer-row">
          <div>
            <strong>{item.fileName}</strong>
            <span class="hint">
              · {t(`transfers.direction_${item.direction}`)}
              · {t(`transfers.status_${item.status}`)}
              · {formatBytes(item.transferredBytes)} / {formatBytes(item.totalBytes)} ({percent(item)}%)
            </span>
          </div>
          {#if item.savedPath && item.status === 'completed'}
            <button class="btn small" onclick={() => onRevealFile(item.transferId)}>
              {t('transfers.reveal')}
            </button>
          {/if}
        </div>
        <div class="progress-bar">
          <div class="progress-fill" style={`width: ${percent(item)}%`}></div>
        </div>
        {#if item.error}
          <p class="error">{item.error}</p>
        {/if}
      </li>
    {/each}
  </ul>
{/if}
