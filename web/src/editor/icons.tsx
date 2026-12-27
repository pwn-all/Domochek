// Line icons on a 24 grid; stroke is currentColor.
const PATHS = {
  select: 'M6 3.5l11 9.2-5 .6 3 6-2.2 1.1-3-6-3.8 3.4z',
  room: 'M4.5 4.5h15v15h-15zM4.5 13h7v6.5',
  wall: 'M4 18L20 6M4 18m-2 0a2 2 0 104 0 2 2 0 10-4 0M20 6m-2 0a2 2 0 104 0 2 2 0 10-4 0',
  fence: 'M5 20V7.5L7 5l2 2.5V20zM15 20V7.5L17 5l2 2.5V20zM2.5 11H5M9 11h6M19 11h2.5M2.5 16H5M9 16h6M19 16h2.5',
  door: 'M5 20V5M5 5a15 15 0 0115 15M3 20h4M18 20h3',
  window: 'M3 9h18v6H3zM3 12h18',
  garage: 'M3 20V8l9-4 9 4v12M6.5 20v-8h11v8M6.5 15h11M6.5 17.5h11',
  add: 'M4 17v-5a2 2 0 012-2h12a2 2 0 012 2v5M4 14h16M6 10V7.5A1.5 1.5 0 017.5 6h9A1.5 1.5 0 0118 7.5V10M6 17v2M18 17v2',
  undo: 'M8 5L4 9l4 4M4 9h10a6 6 0 010 12h-3',
  redo: 'M16 5l4 4-4 4M20 9H10a6 6 0 000 12h3',
  fit: 'M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5M9 9h6v6H9z',
  plus: 'M12 5v14M5 12h14',
  minus: 'M5 12h14',
  close: 'M6 6l12 12M18 6L6 18',
  trash: 'M5 7h14M10 7V4.5h4V7M7 7l1 12.5h8L17 7M10.5 10.5v6M13.5 10.5v6',
  copy: 'M8.5 8.5h11v11h-11zM5 15.5h-.5v-11h11V5',
  roof: 'M3 12l9-7 9 7M6 10v9M18 10v9M6 14h12',
  rotate: 'M19 12a7 7 0 11-2.4-5.3M19 4v4.5h-4.5',
  flipSide: 'M3 12h18M7 9V4a8 8 0 018 5M7 15v5a8 8 0 008-5',
  flipHinge: 'M12 3v18M4 17V8a8 8 0 015 6M20 17V8a8 8 0 00-5 6',
  gear: 'M5 8h9M18 8h1M5 16h1M10 16h9M16 8m-2 0a2 2 0 104 0 2 2 0 10-4 0M8 16m-2 0a2 2 0 104 0 2 2 0 10-4 0',
  search: 'M11 11m-6 0a6 6 0 1012 0 6 6 0 10-12 0M15.5 15.5L20 20',
} as const

export type IconName = keyof typeof PATHS

export function Icon({ name }: { name: IconName }) {
  return (
    <svg className="pe-icon" viewBox="0 0 24 24" width={22} height={22} aria-hidden>
      <path d={PATHS[name]} />
    </svg>
  )
}
