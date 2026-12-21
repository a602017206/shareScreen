/**
 * 国际化字典加载与文案查找（默认 `zh-CN`，缺失键回落中文后再回落原 key）。
 */

import zhCN from '../locales/zh-CN.json'
import en from '../locales/en.json'
import type { Locale } from './types'

const dictionaries: Record<Locale, Record<string, string>> = {
  'zh-CN': zhCN,
  en,
}

export function normalizeLocale(raw: string): Locale {
  return raw === 'en' || raw.toLowerCase().startsWith('en-') ? 'en' : 'zh-CN'
}

export function translate(locale: Locale, key: string): string {
  return dictionaries[locale]?.[key] ?? dictionaries['zh-CN']?.[key] ?? key
}
