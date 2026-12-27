import { useEffect, useState } from 'react'
import { get } from './api'
import { useStore } from './store'

export interface PluginSetting { id: string; label: string; secret?: boolean; optional?: boolean }
export interface Plugin {
  id: string
  name: string
  version: string
  description?: string
  author?: string
  homepage?: string
  license?: string
  permissions: ('network' | 'events' | 'control' | 'notify')[]
  enabled: boolean
  status: 'running' | 'stopped' | 'failed'
  error?: string | null
  logs: string[]
  settings: PluginSetting[]
  values: Record<string, unknown>
}

/** Refetched whenever the hub says something about plugins changed. */
export function usePlugins(): Plugin[] {
  const version = useStore((s) => s.pluginsVersion), admin = useStore((s) => s.user?.admin), ready = useStore((s) => s.link === 'live')
  const [list, setList] = useState<Plugin[]>([])
  // Others get a refusal, and every refusal is a line in the journal.
  useEffect(() => { if (admin) void get<Plugin[]>('/plugins').then(setList, () => {}) }, [version, admin, ready])
  return list
}
