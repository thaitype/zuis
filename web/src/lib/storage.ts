/** Browser storage that never throws: what cannot be kept is forgotten. */
export function read(key: string): string | null {
  try {
    return localStorage.getItem(key)
  } catch {
    return null
  }
}

export function write(key: string, value: string | null): void {
  try {
    if (value === null) localStorage.removeItem(key)
    else localStorage.setItem(key, value)
  } catch {
    // Storage is unavailable: the choice is not remembered.
  }
}

export function readFlag(key: string, fallback: boolean): boolean {
  const raw = read(key)
  return raw === '1' ? true : raw === '0' ? false : fallback
}

export const writeFlag = (key: string, value: boolean): void => write(key, value ? '1' : '0')

export function readJson<T>(key: string): T | null {
  try {
    return JSON.parse(read(key) ?? 'null') as T | null
  } catch {
    return null
  }
}
