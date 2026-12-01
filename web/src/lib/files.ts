import type { Entry } from './types'

export type Kind = 'folder' | 'image' | 'video' | 'audio' | 'pdf' | 'markdown' | 'code' | 'text' | 'office' | 'archive' | 'other'

const CODE = new Set(['rs', 'py', 'js', 'mjs', 'ts', 'tsx', 'jsx', 'css', 'scss', 'html', 'htm', 'json', 'yaml', 'yml', 'toml', 'sh', 'zsh', 'bash', 'rb', 'go', 'java', 'c', 'h', 'cpp', 'hpp', 'swift', 'kt', 'sql', 'xml', 'ini', 'conf', 'php', 'lua', 'gradle', 'plist', 'csv', 'tsv', 'jsonl'])
const TEXT = new Set(['txt', 'log', 'cfg', 'env', 'ics', 'srt', 'vtt', 'tex', 'rst', 'org', 'properties', 'mobileconfig', 'gitignore', 'stashignore', 'stash-noai'])
const OFFICE = new Set(['docx', 'xlsx', 'pptx'])
const ARCHIVE = new Set(['zip', 'gz', 'tar', 'tgz', '7z', 'rar', 'bz2', 'xz', 'dmg', 'iso'])

export function kindOf(e: Pick<Entry, 'is_dir' | 'ext' | 'mime' | 'name'>): Kind {
  if (e.is_dir) return 'folder'
  const ext = (e.ext ?? '').toLowerCase()
  const mime = e.mime ?? ''
  if (mime.startsWith('image/') && ext !== 'svg') return 'image'
  if (ext === 'svg') return 'image'
  if (mime.startsWith('video/')) return 'video'
  if (mime.startsWith('audio/')) return 'audio'
  if (ext === 'pdf') return 'pdf'
  if (ext === 'md' || ext === 'markdown') return 'markdown'
  if (OFFICE.has(ext)) return 'office'
  if (CODE.has(ext)) return 'code'
  if (TEXT.has(ext) || mime.startsWith('text/') || (!ext && e.name.startsWith('.'))) return 'text'
  if (ARCHIVE.has(ext)) return 'archive'
  return 'other'
}

export const badge = (e: Pick<Entry, 'ext' | 'is_dir'>) => (e.is_dir ? '' : (e.ext ?? '').slice(0, 4).toUpperCase() || 'FILE')
export const hasThumb = (e: Pick<Entry, 'is_dir' | 'ext' | 'mime' | 'name'>) => {
  const k = kindOf(e)
  return k === 'image' ? e.ext !== 'svg' && e.ext !== 'heic' : k === 'video'
}
export const previewable = (e: Pick<Entry, 'is_dir' | 'ext' | 'mime' | 'name'>) => {
  const k = kindOf(e)
  return k !== 'folder' && k !== 'archive' && k !== 'other'
}

export const LANG: Record<string, string> = { rs: 'rust', py: 'python', js: 'javascript', mjs: 'javascript', ts: 'typescript', tsx: 'typescript', jsx: 'javascript', sh: 'bash', zsh: 'bash', bash: 'bash', rb: 'ruby', yml: 'yaml', htm: 'xml', html: 'xml', plist: 'xml', mobileconfig: 'xml', h: 'c', hpp: 'cpp', kt: 'kotlin', md: 'markdown', conf: 'ini', jsonl: 'json' }

export const baseName = (p: string) => p.split('/').filter(Boolean).pop() ?? p
export const parentPath = (p: string) => '/' + p.split('/').filter(Boolean).slice(0, -1).join('/')
export const joinPath = (dir: string, name: string) => (dir === '/' ? `/${name}` : `${dir.replace(/\/$/, '')}/${name}`)
export const crumbs = (p: string) => {
  const parts = p.split('/').filter(Boolean)
  return parts.map((name, i) => ({ name, path: '/' + parts.slice(0, i + 1).join('/') }))
}
export const filesUrl = (p: string) => '/files' + p.split('/').map(encodeURIComponent).join('/').replace(/^\/?/, '/').replace(/\/+$/, '').replace(/^\/$/, '')
