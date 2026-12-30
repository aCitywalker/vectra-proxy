const UNITS = ['B', 'KB', 'MB', 'GB', 'TB'] as const

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B'
  const exponent = Math.min(
    Math.floor(Math.log(bytes) / Math.log(1024)),
    UNITS.length - 1,
  )
  const value = bytes / 1024 ** exponent
  const decimals = exponent === 0 ? 0 : value >= 100 ? 0 : value >= 10 ? 1 : 2
  return `${value.toFixed(decimals)} ${UNITS[exponent]}`
}

export function formatSpeed(bytesPerSec: number): string {
  return `${formatBytes(bytesPerSec)}/s`
}

export function formatDuration(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return '00:00:00'
  const hrs = Math.floor(seconds / 3600)
  const mins = Math.floor((seconds % 3600) / 60)
  const secs = Math.floor(seconds % 60)
  return [hrs, mins, secs].map((n) => String(n).padStart(2, '0')).join(':')
}

export function formatRelativeTime(timestampMs: number): string {
  const diffSec = Math.max(0, Math.floor((Date.now() - timestampMs) / 1000))
  if (diffSec < 60) return '刚刚'
  if (diffSec < 3600) return `${Math.floor(diffSec / 60)} 分钟前`
  if (diffSec < 86400) return `${Math.floor(diffSec / 3600)} 小时前`
  return `${Math.floor(diffSec / 86400)} 天前`
}

/**
 * Formats a Unix millisecond timestamp using the user's local timezone (YYYY-MM-DD HH:mm:ss).
 */
export function formatLocalDateTime(
  timestampMs: number | null | undefined,
  emptyLabel = '尚未更新',
): string {
  if (timestampMs == null || !Number.isFinite(timestampMs) || timestampMs <= 0) {
    return emptyLabel
  }
  const d = new Date(timestampMs)
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`
}

/**
 * Masks query tokens, path-based subscription keys, and credentials in subscription URLs
 * for safe UI display.
 */
export function maskSubscriptionUrl(rawUrl: string): string {
  try {
    const parsed = new URL(rawUrl.trim())
    const maskedAuth = parsed.username ? '***@' : ''
    const maskedQuery = parsed.search ? '?***' : ''
    const segments = parsed.pathname.split('/')
    let prevLower = ''
    const maskedPath = segments
      .map((seg) => {
        if (!seg || seg.includes('***')) {
          if (seg) prevLower = seg.toLowerCase()
          return seg
        }
        const dotIdx = seg.lastIndexOf('.')
        const hasExt = dotIdx > 0 && seg.length - dotIdx <= 5
        const stem = hasExt ? seg.slice(0, dotIdx) : seg
        const ext = hasExt ? seg.slice(dotIdx) : ''
        const isTokenChars = /^[A-Za-z0-9_-]+$/.test(stem)
        const hasDigit = /\d/.test(stem)
        const hasUpper = /[A-Z]/.test(stem)
        const hasLower = /[a-z]/.test(stem)
        const isHex = /^[0-9a-fA-F-]+$/.test(stem)
        const afterSubPrefix = [
          'link',
          'sub',
          'subscribe',
          's',
          'newlook',
          'token',
          'get',
          'clash',
          'api',
          'v1',
          'v2',
        ].includes(prevLower)

        const isSecret =
          isTokenChars &&
          ((stem.length >= 16 &&
            (isHex || (hasDigit && (hasLower || hasUpper)) || (hasUpper && hasLower))) ||
            (!hasExt &&
              afterSubPrefix &&
              stem.length >= 8 &&
              ((hasDigit && (hasLower || hasUpper)) || (hasUpper && hasLower) || isHex)))

        prevLower = seg.toLowerCase()
        return isSecret ? `${stem.slice(0, 4)}***${ext}` : seg
      })
      .join('/')
    return `${parsed.protocol}//${maskedAuth}${parsed.host}${maskedPath}${maskedQuery}`
  } catch {
    return rawUrl.length > 36 ? `${rawUrl.slice(0, 24)}***` : rawUrl
  }
}
