import { describe, expect, it } from 'vitest';
import { render } from '@testing-library/react';
import { Bars, Hypnogram, extent, path, runs, scale } from './charts.tsx';

describe('chart geometry', () => {
  it('scales, and a flat domain sits in the middle', () => {
    expect(scale(5, 0, 10, 0, 100)).toBe(50);
    expect(scale(0, 0, 10, 100, 0)).toBe(100);
    expect(scale(3, 3, 3, 0, 10)).toBe(5);
  });
  it('pads extents', () => {
    expect(extent([10, 20], 0.1)).toEqual([9, 21]);
    expect(extent([5, 5])).toEqual([4, 6]);
    expect(extent([])).toEqual([0, 1]);
  });
  it('breaks a line across a gap', () => {
    const id = (v: number) => v;
    expect(path([[0, 1], [300, 2], [5000, 3]], id, id)).toBe('M0.0,1.0L300.0,2.0M5000.0,3.0');
  });
  it('groups stage runs', () => {
    expect(runs([1, 1, 0, 0, 0, 3])).toEqual([[1, 0, 2], [0, 2, 3], [3, 5, 1]]);
    expect(runs([])).toEqual([]);
  });
});

describe('charts', () => {
  it('draws one bar per run of a stage', () => {
    const { container } = render(<Hypnogram codes={[3, 1, 1, 0, 0, 2]} width={60} />);
    const rects = [...container.querySelectorAll('rect')];
    expect(rects.map((r) => r.getAttribute('data-stage'))).toEqual(['Awake', 'Light', 'Deep', 'REM']);
    expect(rects[1]!.getAttribute('width')).toBe('20');
  });
  it('skips unknown nights and draws the baseline', () => {
    const { container } = render(<Bars values={[50, null, 52]} baseline={51} color="red" label="HR" />);
    expect(container.querySelectorAll('rect')).toHaveLength(2);
    expect(container.querySelectorAll('line')).toHaveLength(1);
  });
});
