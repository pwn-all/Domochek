// Materials for one part of the house that appears, dissolves and gets cut as a unit.
import * as THREE from 'three'
import type { RoomType } from '../lib/types'
import { NEVER, STEP } from './close'
import { floorTextures, surfaceOf } from './textures'

/** uCut: walls end at this height above their floor. uFade: 1 solid … 0 gone, as a screen-door dissolve (no sorting, works in shadows). */
export interface Fx { uCut: { value: number }; uFade: { value: number }; /** Snow on whatever faces up. */ uSnow?: { value: number }; /** Walls that make way for the camera, see close.ts. */ uNear?: { value: THREE.Vector4 } }
const UNCUT = { value: 1e4 }, BARE = { value: 0 }, WHOLE = { value: NEVER }
/** `aBase` for the top of a wall piece starting at `y0`. Tops exist to be looked at from above: with `uCut` at COVERED they are not drawn. */
export const lid = (y0: number) => -2 - y0, COVERED = 1000

/** `core`: the inside of a wall, seen where it is lowered. It is painted like the top of a cut wall, whichever way its faces look. */
function patch<T extends THREE.Material>(m: T, fx: Fx, cut: boolean, core = false): T {
  m.onBeforeCompile = (s) => {
    s.uniforms.uCut = cut ? fx.uCut : UNCUT
    s.uniforms.uFade = fx.uFade
    s.uniforms.uSnow = fx.uSnow ?? BARE
    s.uniforms.uNear = (cut && fx.uNear) || WHOLE
    s.vertexShader = s.vertexShader
      .replace('#include <common>', '#include <common>\nuniform float uCut;\nattribute float aBase;\nvarying float vUp;\nvarying vec3 vAt;')
      .replace('void main() {', 'void main() {\nvUp = 0.0;')
      .replace('#include <beginnormal_vertex>', '#include <beginnormal_vertex>\nvUp = normalize(mat3(modelMatrix) * objectNormal).y;')
      // Parts that start above the cut (lintels) collapse to nothing instead of leaving a lid over the opening.
      .replace('#include <begin_vertex>', '#include <begin_vertex>\ntransformed.y = min(transformed.y, uCut);\nbool isLid = aBase <= -2.0;\nif ((isLid ? -aBase - 2.0 : aBase) >= uCut || (isLid && uCut == 1000.0)) transformed = vec3(0.0);\nvAt = vec3((modelMatrix * vec4(transformed, 1.0)).xz, transformed.y);')
    s.fragmentShader = s.fragmentShader
      .replace('#include <common>', '#include <common>\nuniform float uFade, uSnow, uCut;\nuniform vec4 uNear;\nvarying float vUp;\nvarying vec3 vAt;')
      .replace('#include <normal_fragment_maps>', core ? 'normal = normalize((viewMatrix * vec4(0.0, 1.0, 0.0, 0.0)).xyz);' : '#include <normal_fragment_maps>')
      .replace('#include <color_fragment>', '#include <color_fragment>\nfloat cover = uSnow * smoothstep(0.25, 0.6, vUp);\ndiffuseColor.rgb = mix(diffuseColor.rgb, vec3(0.95, 0.97, 1.0), cover);\n#ifdef LAMBERT\ntotalEmissiveRadiance += 0.3 * cover;\n#endif')
      .replace(
        '#include <clipping_planes_fragment>',
        '#include <clipping_planes_fragment>\nif (uFade < 1.0 && fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715)))) >= uFade) discard;\nfloat ahead = dot(vAt.xy, uNear.xy) - uNear.z;\nif (ahead > 0.0 && vAt.z > mix(uCut, min(uCut, uNear.w), smoothstep(0.0, ' + STEP + ', ahead)) + 0.002) discard;',
      )
  }
  m.customProgramCacheKey = () => 'domochek-fx' + core
  return m
}

export function partMaterials(fx: Fx) {
  const lambert = (cut: boolean, p: THREE.MeshLambertMaterialParameters = {}) => patch(new THREE.MeshLambertMaterial({ vertexColors: true, ...p }), fx, cut)
  const glass: THREE.MeshLambertMaterialParameters = { vertexColors: false, color: 0xb9c6c8, transparent: true, opacity: 0.4, depthWrite: false }
  const floors = new Map<string, THREE.Material>()
  const all: THREE.Material[] = []
  const keep = <T extends THREE.Material>(m: T) => (all.push(m), m)
  return {
    fx,
    /** Walls, frames, door leaves: cut with the level. */
    wall: keep(lambert(true)),
    core: keep(patch(new THREE.MeshLambertMaterial({ color: 0xc8b9ab, side: THREE.BackSide }), fx, true, true)),
    wallGlass: keep(lambert(true, glass)),
    /** Furniture, devices, roofs: never cut. */
    solid: keep(lambert(false)),
    glass: keep(lambert(false, glass)),
    depthCut: keep(patch(new THREE.MeshDepthMaterial(), { ...fx, uNear: undefined }, true)),
    depth: keep(patch(new THREE.MeshDepthMaterial(), fx, false)),
    floor(type: RoomType | undefined) {
      const surface = surfaceOf(type), map = floorTextures()[surface]
      let m = floors.get(surface)
      if (!m) floors.set(surface, (m = keep(patch(new THREE.MeshLambertMaterial({ color: map ? 0xffffff : 0xe8e3dd, map }), fx, false))))
      return m
    },
    dispose: () => all.forEach((m) => m.dispose()),
  }
}
/** Warm sheet in a window, additive, cut with its wall. */
export const paneMaterial = (fx: Fx) =>
  patch(new THREE.MeshBasicMaterial({ color: 0xffc27a, transparent: true, opacity: 0, blending: THREE.AdditiveBlending, depthWrite: false, side: THREE.DoubleSide }), fx, true)

export type PartMaterials = ReturnType<typeof partMaterials>
