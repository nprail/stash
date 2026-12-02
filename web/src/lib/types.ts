import type { components } from './api-schema'
type S = components['schemas']

// generated from the server's OpenAPI document (npm run gen:api)
export type Entry = S['Entry']
export type Level = S['Level']
export type ListResponse = S['ListResponse'] & { traverse_only?: boolean; drive?: boolean }
export type SearchHit = S['SearchHit'] & { cos?: number | null }
export type SearchResult = S['SearchResult']
export type Share = S['Share']
export type IndexStatus = S['IndexStatus'] & Record<string, any>
export type PublicShare = S['PublicShare'] & { ext?: string | null; mime?: string | null; downloads_left?: number | null }
export type Token = S['Token']

// shapes the OpenAPI doc leaves open
export interface AiStatus { enabled: boolean; blocked?: boolean; provider: string; model?: string; local_only: boolean; leaves_network?: boolean; endpoint_host?: string }
export interface UserShare {
  id: number; path: string; name: string; is_dir: boolean; size: number; mtime: number; mime: string | null; ext: string | null
  level: 'read' | 'write'; effective: 'read' | 'write' | 'none'; created_at: number
  owner: { id: number; name: string }; user: { id: number; name: string }
}
export interface Me {
  user: { id: number; name: string; role: 'admin' | 'user' | 'guest'; totp_enabled: boolean; passkeys: number; created_at: number }
  csrf: string | null
  ai: AiStatus
  semantic: boolean
  base_url?: string | null
}
export interface Hook { id: number; url: string; events: string[]; path_prefix: string | null; glob: string | null; enabled: boolean; status: 'healthy' | 'failing' | 'pending' | 'none'; last_delivery_at: number | null; last_error: string | null; failed_24h: number; pending: number }
export interface Delivery { id: number; event: string; status: string; attempts: number; last_error: string | null; response_code: number | null; at: number; next_at: number; payload: unknown }
export interface UserRow { id: number; name: string; role: 'admin' | 'user'; totp_enabled: boolean; passkeys: number; disabled: boolean; created_at: number; grants: { drive: string; path: string; level: Level }[] }
export interface TrashItem { id: number; name: string; original_path: string; is_dir: boolean; size: number; trashed_at: number; trashed_by: string | null; ext: string | null }
export interface AuditRow { id: number; at: number; user: string | null; action: string; target: string | null; ip: string | null; detail: string | null }
export interface SettingsRes {
  ai: { provider: string; endpoint: string | null; model: string | null; local_only: boolean; has_api_key: boolean }
  semantic: boolean; load_threshold: number; threads: number; trash_retention_days: number; base_url: string | null
  status: AiStatus
}
export interface Source { n: number; name: string; path: string; loc: string | null; snippet: { t: string; h: boolean }[] | null; ext: string | null }
