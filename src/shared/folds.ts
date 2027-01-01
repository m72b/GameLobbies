export function parseFolds(text: string | null): string[] {
  try {
    const value: unknown = JSON.parse(text ?? '[]')
    return Array.isArray(value) ? value.filter((item): item is string => typeof item === 'string') : []
  } catch { return [] }
}

export const toggleFold = (names: string[], name: string, open: boolean) => open ? [...new Set([...names, name])] : names.filter(item => item !== name)

export const firstLine = (text: string) => text.split(/\r?\n/).map(line => line.trim()).find(Boolean) ?? ''
