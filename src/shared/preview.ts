// Preview kind of an art URL.

export type PreviewKind = 'image' | 'video'

export function previewKind(thumb: string, animated: boolean): PreviewKind | null {
  let path: string
  try { path = new URL(thumb).pathname.toLowerCase() } catch { return null }
  if (path.endsWith('.webm') || path.endsWith('.mp4')) return animated && path.endsWith('.webm') ? 'video' : null
  return 'image'
}

export function artPreview(cover: { thumb: string; url: string }, animated: boolean): { kind: PreviewKind; src: string } | null {
  for (const src of [cover.thumb, cover.url]) {
    if (!src) continue
    const kind = previewKind(src, animated)
    if (kind) return { kind, src }
  }
  return null
}
