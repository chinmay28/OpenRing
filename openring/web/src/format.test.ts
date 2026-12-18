import { describe, expect, it } from 'vitest';
import { ago, clock, day, duration, nightTitle, num, percent, signed, versus } from './format.ts';
import { T0 } from './test/fake.ts';

describe('format', () => {
  it('durations', () => {
    expect(duration(7 * 3600 + 42 * 60)).toBe('7h 42m');
    expect(duration(8 * 3600 + 5 * 60)).toBe('8h 05m');
    expect(duration(45 * 60)).toBe('45m');
    expect(duration(null)).toBe('—');
  });
  it('times and days', () => {
    expect(clock(T0)).toBe('23:00');
    expect(day(T0)).toBe('Mon 1 Dec');
    expect(nightTitle(T0, T0 + 8 * 3600)).toBe('Mon 1 → Tue 2 Dec');
    expect(nightTitle(T0 + 3600, T0 + 7200)).toBe('Tue 2 Dec');
    expect(nightTitle(T0 - 86_400, T0)).toBe('Sun 30 Nov → Mon 1 Dec');
  });
  it('numbers', () => {
    expect(num(48.4)).toBe('48');
    expect(num(35.46, 1)).toBe('35.5');
    expect(num(null)).toBe('—');
    expect(signed(0.3)).toBe('+0.3');
    expect(signed(-0.25)).toBe('−0.3');
    expect(signed(0.01)).toBe('±0.0');
    expect(signed(-4, 0)).toBe('−4');
    expect(percent(0.94)).toBe('94%');
    expect(percent(88)).toBe('88%');
  });
  it('against a baseline', () => {
    expect(versus(52, { mean: 50 })).toEqual({ delta: 2, higher: true });
    expect(versus(52, null)).toBeNull();
    expect(versus(null, { mean: 50 })).toBeNull();
  });
  it('how long ago', () => {
    expect(ago(1000, 1030)).toBe('just now');
    expect(ago(1000, 1000 + 300)).toBe('5 min ago');
    expect(ago(1000, 1000 + 3 * 3600)).toBe('3 h ago');
    expect(ago(1000, 1000 + 86_400)).toBe('1 day ago');
    expect(ago(1000, 1000 + 3 * 86_400)).toBe('3 days ago');
  });
});
