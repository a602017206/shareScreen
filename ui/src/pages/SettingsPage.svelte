<!--
  设置页：界面语言切换、主控热切换焦点策略（KeepFocus / ReturnHome）与全局热键配置。
  仅通过 props 接收状态与回调，不直接访问 IPC。
-->
<script lang="ts">
  import type { FocusSwitchPolicy, Locale } from '../lib/types'

  interface Props {
    t: (key: string) => string
    locale: Locale
    focusPolicy: FocusSwitchPolicy
    claimHotkey: string
    busy: boolean
    errorMsg: string
    diagSavedPath: string
    onChangeLocale: (next: string) => void
    onChangeFocusPolicy: (next: FocusSwitchPolicy) => void
    onSaveHotkey: (next: string) => void
    onExportDiagnostics: () => void
  }

  let {
    t,
    locale,
    focusPolicy,
    claimHotkey,
    busy,
    errorMsg,
    diagSavedPath,
    onChangeLocale,
    onChangeFocusPolicy,
    onSaveHotkey,
    onExportDiagnostics,
  }: Props = $props()

  let hotkeyDraft = $state('')

  $effect(() => {
    hotkeyDraft = claimHotkey
  })

  function handleLocaleChange(event: Event) {
    const target = event.currentTarget as HTMLSelectElement
    onChangeLocale(target.value)
  }

  function handlePolicyChange(event: Event) {
    const target = event.currentTarget as HTMLSelectElement
    onChangeFocusPolicy(target.value as FocusSwitchPolicy)
  }
</script>

<h2>{t('settings.title')}</h2>

{#if errorMsg}
  <p class="error">{t('devices.error')}: {errorMsg}</p>
{/if}

<label class="field">
  <span>{t('settings.locale')}</span>
  <select value={locale} onchange={handleLocaleChange}>
    <option value="zh-CN">{t('settings.locale_zh')}</option>
    <option value="en">{t('settings.locale_en')}</option>
  </select>
</label>
<p class="hint">{t('settings.locale_hint')}</p>

<label class="field">
  <span>{t('settings.focus_policy')}</span>
  <select value={focusPolicy} disabled={busy} onchange={handlePolicyChange}>
    <option value="keepFocus">{t('settings.policy_keep')}</option>
    <option value="returnHome">{t('settings.policy_home')}</option>
  </select>
</label>

<div class="pair-form">
  <label>
    <span>{t('settings.claim_hotkey')}</span>
    <input bind:value={hotkeyDraft} placeholder="CommandOrControl+Shift+S" />
  </label>
  <button
    class="btn primary"
    disabled={busy || hotkeyDraft.trim().length === 0}
    onclick={() => onSaveHotkey(hotkeyDraft.trim())}
  >
    {t('settings.save_hotkey')}
  </button>
</div>

<h3 class="sub-heading">{t('settings.diagnostics')}</h3>
<div class="actions">
  <button class="btn ghost" disabled={busy} onclick={onExportDiagnostics}>
    {t('settings.export_diagnostics')}
  </button>
</div>
{#if diagSavedPath}
  <p class="hint">{t('settings.diagnostics_saved')}: {diagSavedPath}</p>
{/if}
