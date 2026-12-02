import type { Entry } from './types'

export type DocFormat = 'txt' | 'md' | 'docx'
const EXT: Record<string, DocFormat> = { txt: 'txt', text: 'txt', md: 'md', markdown: 'md', docx: 'docx' }

/** Which files the built-in editor opens. */
export const docFormat = (e: Pick<Entry, 'is_dir' | 'ext' | 'name'>): DocFormat | null => (e.is_dir ? null : EXT[(e.ext ?? e.name.split('.').pop() ?? '').toLowerCase()] ?? null)
export const editUrl = (path: string) => '/edit' + path.split('/').map(encodeURIComponent).join('/').replace(/^\/?/, '/')

export interface OpenedDoc {
  path: string; name: string; format: DocFormat; html: string; writable: boolean
  lossy: boolean; warnings: string[]; note: string | null; etag: string; size: number
}
