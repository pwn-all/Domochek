/** For the home's place; without one, a pleasant sun that follows the clock. */
export const sunAt = (t: number, place: { lat: number; lon: number } | null) => (place ? sunPosition(t, place.lat, place.lon) : sunPosition(t, 48, -new Date(t).getTimezoneOffset() / 4))

/** Where the sun is, in degrees: compass azimuth and altitude above the horizon. Same formulas as src/sun.rs. */
export function sunPosition(t: number, lat: number, lon: number): { azimuth: number; altitude: number } {
  const rad = Math.PI / 180, d = t / 86_400_000 - 10_957.5
  const g = (357.529 + 0.98560028 * d) * rad
  const l = (280.459 + 0.98564736 * d + 1.915 * Math.sin(g) + 0.02 * Math.sin(2 * g)) * rad
  const e = (23.439 - 0.00000036 * d) * rad
  const ra = Math.atan2(Math.cos(e) * Math.sin(l), Math.cos(l)), dec = Math.asin(Math.sin(e) * Math.sin(l))
  const h = (280.46061837 + 360.98564736629 * d + lon) * rad - ra, p = lat * rad
  const altitude = Math.asin(Math.sin(p) * Math.sin(dec) + Math.cos(p) * Math.cos(dec) * Math.cos(h))
  const azimuth = Math.atan2(-Math.sin(h) * Math.cos(dec), Math.sin(dec) * Math.cos(p) - Math.cos(dec) * Math.cos(h) * Math.sin(p))
  return { azimuth: ((azimuth / rad) % 360 + 360) % 360, altitude: altitude / rad }
}

/** Below this the moon has taken over. */
export const isNight = (sun: { altitude: number }) => sun.altitude < -4
