import { describe, expect, it } from 'vitest'
import { formatBytes, formatDuration, formatSpeed, maskSubscriptionUrl } from '../format'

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

  it('masks sensitive query parameters and credentials in subscription URLs', () => {
    expect(
      maskSubscriptionUrl('https://user:secret@sub.example.com/api/sub?token=abc123&flag=1'),
    ).toBe('https://***@sub.example.com/api/sub?***')
    expect(maskSubscriptionUrl('https://sub.example.com/plain.yaml')).toBe(
      'https://sub.example.com/plain.yaml',
    )
  })
})
