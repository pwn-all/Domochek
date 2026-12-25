// Soft light round whatever is selected: on the ground under it, or on the wall behind it.
import { useFrame, useThree } from '@react-three/fiber'
import { useEffect, useMemo, useRef } from 'react'
import * as THREE from 'three'
import type { Id } from '../lib/types'
import { drawnOf, Spring, type Runtime } from './runtime'

const QUAD = new THREE.PlaneGeometry(2, 2)
const VERTEX = `varying vec2 vAt; uniform vec2 uHalf; uniform float uReach;
void main() { vAt = position.xy * (uHalf + uReach); gl_Position = projectionMatrix * modelViewMatrix * vec4(vAt, 0.0, 1.0); }`
const FRAGMENT = `varying vec2 vAt; uniform vec2 uHalf; uniform float uReach, uRound, uAlpha; uniform vec3 uColor;
void main() {
  float r = min(uHalf.x, uHalf.y) * uRound; vec2 q = abs(vAt) - uHalf + r;
  float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r, out01 = max(0.0, 1.0 - max(d, 0.0) / uReach);
  // It fades inwards too: a pond stays blue.
  gl_FragColor = vec4(uColor, uAlpha * out01 * out01 * exp(min(d, 0.0) * 5.0));
  #include <colorspace_fragment>
}`

/** Nothing of it reaches into the corners of its box, like a round table or a pond. */
export function isRound(g: THREE.BufferGeometry): boolean {
  if (!g.boundingBox) g.computeBoundingBox()
  const at = g.getAttribute('position'), mid = g.boundingBox!.getCenter(new THREE.Vector3()), size = g.boundingBox!.getSize(new THREE.Vector3())
  for (let i = 0; i < at.count; i++) if (Math.abs(at.getX(i) - mid.x) > size.x * 0.4 && Math.abs(at.getZ(i) - mid.z) > size.z * 0.4) return false
  return true
}

export function Glow({ id, wall, color, rt }: { id: Id | null; /** It is fixed to a wall. */ wall: boolean; color: number; rt: Runtime }) {
  const mesh = useRef<THREE.Mesh>(null), show = useRef(new Spring(0)), of = useRef<{ g: THREE.BufferGeometry; round: boolean } | null>(null), invalidate = useThree((s) => s.invalidate)
  const mat = useMemo(() => new THREE.ShaderMaterial({ vertexShader: VERTEX, fragmentShader: FRAGMENT, transparent: true, depthWrite: false, uniforms: { uHalf: { value: new THREE.Vector2() }, uReach: { value: 0 }, uRound: { value: 0 }, uAlpha: { value: 0 }, uColor: { value: new THREE.Color() } } }), [])
  useEffect(() => () => mat.dispose(), [mat])
  useEffect(() => { show.current.v = 0; invalidate() }, [id, invalidate])
  useFrame((_, delta) => {
    const m = mesh.current!, o = id ? drawnOf(rt, id).model : null
    let seen = o instanceof THREE.Mesh
    for (let p = o; p && seen; p = p.parent) seen = p.visible
    m.visible = seen
    if (!seen) return
    const body = o as THREE.Mesh, g = body.geometry, u = mat.uniforms
    if (of.current?.g !== g) of.current = { g, round: isRound(g) }
    body.updateWorldMatrix(true, false)
    const mid = g.boundingBox!.getCenter(new THREE.Vector3()), size = g.boundingBox!.getSize(new THREE.Vector3()), scale = new THREE.Vector3().setFromMatrixScale(body.matrixWorld)
    const { levelId, out } = body.userData, low = body.localToWorld(mid.clone().setY(g.boundingBox!.min.y)), foot = low.y - (rt.levels.get((out ? 'yard:' : '') + levelId)?.y ?? 0)
    const back = wall && foot > 0.1
    if (back) m.position.copy(body.localToWorld(mid.clone().setZ(g.boundingBox!.min.z))), u.uHalf!.value.set(size.x * scale.x, size.y * scale.y)
    else m.position.copy(low), u.uHalf!.value.set(size.x * scale.x, size.z * scale.z)
    u.uHalf!.value.multiplyScalar(0.5)
    body.getWorldQuaternion(m.quaternion)
    if (!back) m.rotateX(-Math.PI / 2)
    // Clear of the floor and of what lies on it; on a table or a wall right on its face.
    m.translateZ(back || foot > 0.1 ? 0.008 : 0.045)
    u.uReach!.value = Math.min(0.4, 0.1 + 0.3 * Math.max(u.uHalf!.value.x, u.uHalf!.value.y))
    u.uRound!.value = !back && of.current!.round ? 1 : 0.15
    u.uColor!.value.set(color)
    if (show.current.step(1, Math.min(delta, 0.05), 6)) invalidate()
    u.uAlpha!.value = 0.75 * show.current.v
  })
  return <mesh ref={mesh} geometry={QUAD} material={mat} renderOrder={1} frustumCulled={false} visible={false} />
}
