/** The owner's units, kept in this browser (the engine always speaks °C). */

export type TempUnit = 'C' | 'F';
const KEY = 'openring.temperature';

export function tempUnit(): TempUnit {
  try {
    return globalThis.localStorage?.getItem(KEY) === 'F' ? 'F' : 'C';
  } catch {
    return 'C';
  }
}

export function setTempUnit(u: TempUnit): void {
  try {
    globalThis.localStorage?.setItem(KEY, u);
  } catch {
    // Storage refused (a private window): the choice lasts for this page only.
  }
}

/** A temperature in the owner's unit, from °C. */
export function temp(c: number, unit: TempUnit = tempUnit()): number {
  return unit === 'F' ? c * 1.8 + 32 : c;
}

/** A temperature difference in the owner's unit, from °C. */
export function tempDelta(c: number, unit: TempUnit = tempUnit()): number {
  return unit === 'F' ? c * 1.8 : c;
}

export function tempLabel(unit: TempUnit = tempUnit()): string {
  return unit === 'F' ? '°F' : '°C';
}
