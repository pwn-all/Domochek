/** For lookups by names that come from devices, plugins and brokers: `constructor` must not find a function of JavaScript itself. */
export const table = <T extends object>(entries: T): T => Object.setPrototypeOf(entries, null) as T
