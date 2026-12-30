import { describe, expect, it } from 'vitest'
import {
  formatBytes,
  formatDuration,
  formatLocalDateTime,
  formatSpeed,
  maskSubscriptionUrl,
} from '../format'

describe('format utilities', () => {
  it('formats byte sizes across units accurately', () => {
    expect(formatBytes(0)).toBe('0 B')
    expect(formatBytes(512)).toBe('512 B')
    expect(formatBytes(1024)).toBe('1.00 KB')
    expect(formatBytes(1024 * 1024 * 12.5)).toBe('12.5 MB')
    expect(formatBytes(1024 ** 3 * 2.34)).toBe('2.34 GB')
  })

  it('formats speeds with /s suffix', () => {
    expect(formatSpeed(0)).toBe('0 B/s')
    expect(formatSpeed(2048)).toBe('2.00 KB/s')
  })

  it('formats durations as HH:MM:SS', () => {
    expect(formatDuration(0)).toBe('00:00:00')
    expect(formatDuration(65)).toBe('00:01:05')
    expect(formatDuration(3661)).toBe('01:01:01')
  })

  it('masks sensitive query parameters, path tokens, and credentials in subscription URLs', () => {
    expect(
      maskSubscriptionUrl('https://user:secret@sub.example.com/api/sub?token=abc123&flag=1'),
    ).toBe('https://***@sub.example.com/api/sub?***')
    expect(maskSubscriptionUrl('https://sub.example.com/plain.yaml')).toBe(
      'https://sub.example.com/plain.yaml',
    )
    expect(
      maskSubscriptionUrl('https://sdk.1maxai.com/newlook/fc850252a80da2c7ced82967f8fe2f96'),
    ).toBe('https://sdk.1maxai.com/newlook/fc85***')
    expect(
      maskSubscriptionUrl('https://example.one/link/Znwmpm8IwsLaUqga?clash=1'),
    ).toBe('https://example.one/link/Znwm***?***')
  })

  it('formats local date-times and preserves explicit empty placeholders', () => {
    expect(formatLocalDateTime(null, '尚未更新')).toBe('尚未更新')
    expect(formatLocalDateTime(undefined, '未计划')).toBe('未计划')
    expect(formatLocalDateTime(0, '尚未更新')).toBe('尚未更新')
    const sample = new Date(2026, 5, 15, 8, 5, 9).getTime()
    expect(formatLocalDateTime(sample)).toBe('2026-06-15 08:05:09')
  })
})
