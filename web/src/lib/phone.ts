/** The key of the person whose phone this very browser is on. The phone tells the hub “I am here” with it, so it is known whatever address it wears. */
const KEY = 'domochek.phone', OF = KEY + '.of'
export const phoneKey = () => localStorage.getItem(KEY)
export const setPhoneKey = (key: string | null, user = '') => {
  if (key) localStorage.setItem(KEY, key), localStorage.setItem(OF, user)
  else localStorage.removeItem(KEY), localStorage.removeItem(OF)
}
/** Whoever signs in here after somebody else must not come home in their name. */
export function phoneOf(user: string) {
  const of = localStorage.getItem(OF)
  if (of && of !== user) setPhoneKey(null)
}

/** What the hub had against it, if anything. */
export async function sayHere(): Promise<string | undefined> {
  const key = phoneKey()
  if (!key || document.hidden) return
  const r = await fetch(`/api/here/${key}`, { method: 'POST' }).catch(() => null)
  // Unlinked meanwhile, on the hub or from another device.
  if (r?.status === 404 && phoneKey() === key) setPhoneKey(null)
  if (r && !r.ok) return ((await r.json().catch(() => ({}))) as { error?: string }).error
}
