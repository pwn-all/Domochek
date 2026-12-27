// Procedural surfaces drawn once on small canvases: nothing is downloaded.
import * as THREE from 'three'
import type { RoomType } from '../lib/types'

// Fixed seed: the same planks and speckles on every load.
function random(seed: number) {
  let s = seed
  return () => ((s = (s * 16807) % 2147483647) - 1) / 2147483646
}

function canvasTexture(size: number, metres: number, draw: (c: CanvasRenderingContext2D, size: number) => void): THREE.CanvasTexture {
  const canvas = document.createElement('canvas')
  canvas.width = canvas.height = size
  draw(canvas.getContext('2d')!, size)
  const tex = new THREE.CanvasTexture(canvas)
  tex.wrapS = tex.wrapT = THREE.RepeatWrapping
  tex.repeat.set(1 / metres, 1 / metres)
  tex.anisotropy = 4
  tex.colorSpace = THREE.SRGBColorSpace
  return tex
}

const planks = (base: [number, number, number], rows: number, gap: string, seed: number) => (c: CanvasRenderingContext2D, size: number) => {
  const rnd = random(seed), h = size / rows
  for (let r = 0; r < rows; r++) {
    let x = -rnd() * size * 0.6
    while (x < size) {
      const len = size * (0.45 + rnd() * 0.4), k = 0.93 + rnd() * 0.12
      c.fillStyle = `rgb(${base.map((v) => Math.round(v * k)).join(',')})`
      c.fillRect(x, r * h, len, h)
      c.fillStyle = gap
      c.fillRect(x, r * h, 1, h)
      x += len
    }
    c.fillStyle = gap
    c.fillRect(0, r * h, size, 1)
  }
}
const tiles = (base: string, grout: string) => (c: CanvasRenderingContext2D, size: number) => {
  c.fillStyle = grout
  c.fillRect(0, 0, size, size)
  c.fillStyle = base
  c.fillRect(2, 2, size - 4, size - 4)
}
const speckle = (base: string, seed: number) => (c: CanvasRenderingContext2D, size: number) => {
  const rnd = random(seed)
  c.fillStyle = base
  c.fillRect(0, 0, size, size)
  for (let i = 0; i < 900; i++) {
    c.fillStyle = rnd() > 0.5 ? 'rgba(255,255,255,0.10)' : 'rgba(0,0,0,0.07)'
    c.fillRect(rnd() * size, rnd() * size, 1 + rnd() * 2, 1 + rnd() * 2)
  }
}

type Surface = 'wood' | 'tile' | 'smallTile' | 'concrete' | 'deck' | 'plain'
const SURFACE: Record<RoomType, Surface> = {
  living: 'wood', bedroom: 'wood', kids: 'wood', office: 'wood', dining: 'wood', hall: 'wood',
  kitchen: 'tile', bathroom: 'smallTile', toilet: 'smallTile', laundry: 'smallTile',
  garage: 'concrete', boiler: 'concrete', storage: 'concrete', terrace: 'deck', other: 'plain',
}
export const surfaceOf = (type: RoomType | undefined): Surface => (type ? SURFACE[type] : 'plain')

let cache: Record<Surface, THREE.Texture | null> | undefined
export function floorTextures() {
  return (cache ??= {
    wood: canvasTexture(256, 1.6, planks([214, 184, 142], 8, 'rgba(120,90,60,0.35)', 7)),
    tile: canvasTexture(128, 0.6, tiles('#dedad5', '#c2bcb5')),
    smallTile: canvasTexture(64, 0.3, tiles('#e0dcd7', '#c4beb8')),
    concrete: canvasTexture(256, 2.5, speckle('#c9c4be', 11)),
    deck: canvasTexture(256, 1.4, planks([176, 160, 140], 10, 'rgba(70,60,50,0.55)', 23)),
    plain: null,
  })
}

let disc: THREE.Texture | undefined
/** Soft disc, transparent at the rim: glow sprites and light pools. */
export function radial(): THREE.Texture {
  if (!disc) {
    disc = canvasTexture(128, 1, (c, size) => {
      const g = c.createRadialGradient(size / 2, size / 2, 0, size / 2, size / 2, size / 2)
      g.addColorStop(0, 'rgba(255,255,255,1)')
      g.addColorStop(0.5, 'rgba(255,255,255,0.35)')
      g.addColorStop(1, 'rgba(255,255,255,0)')
      c.fillStyle = g
      c.fillRect(0, 0, size, size)
    })
    disc.wrapS = disc.wrapT = THREE.ClampToEdgeWrapping
  }
  return disc
}

/** Diagonal hatch for "no data here". */
export const hatch = (() => {
  let tex: THREE.Texture | undefined
  return () =>
    (tex ??= canvasTexture(32, 0.35, (c, size) => {
      c.strokeStyle = 'rgba(255,255,255,0.9)'
      c.lineWidth = 2.2
      for (const o of [-size, 0, size]) {
        c.beginPath()
        c.moveTo(o, size)
        c.lineTo(o + size, 0)
        c.stroke()
      }
    }))
})()
