import zhCN from '../locales/zh-CN.json'
import en from '../locales/en.json'

export type Locale = 'zh-CN' | 'en'

const dictionaries: Record<Locale, Record<string, string>> = {
  'zh-CN': zhCN,
  en,
}

let current: Locale = 'zh-CN'

export function setLocale(locale: string): Locale {
  if (locale === 'en') {
    current = 'en'
  } else {
    current = 'zh-CN'
  }
  return current
}

export function getLocale(): Locale {
  return current
}

export function t(key: string): string {
  const primary = dictionaries[current]?.[key]
  if (primary) return primary
  const fallback = dictionaries['zh-CN']?.[key]
  if (fallback) return fallback
  return key
}
