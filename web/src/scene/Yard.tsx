// The ground the whole house stands on. It dissolves when a floor is opened.
import { useFrame } from '@react-three/fiber'
import { useEffect, useMemo, useRef } from 'react'
import * as THREE from 'three'
import { phase, Spring, useRedraw, type Runtime } from './runtime'
import type { Lot } from './yard'

const CORNER = 1.4
export function lotGeometry({ x0, y0, x1, y1 }: Lot) {
  const s = new THREE.Shape()
  s.absarc(x1 - CORNER, y1 - CORNER, CORNER, 0, Math.PI / 2).absarc(x0 + CORNER, y1 - CORNER, CORNER, Math.PI / 2, Math.PI)
  s.absarc(x0 + CORNER, y0 + CORNER, CORNER, Math.PI, Math.PI * 1.5).absarc(x1 - CORNER, y0 + CORNER, CORNER, Math.PI * 1.5, Math.PI * 2)
  // The shape's y is the plan's y, which is z in 3D.
  return new THREE.ShapeGeometry(s, 10).rotateX(Math.PI / 2)
}

export function Yard({ lot, shown, dark, rt }: { lot: Lot; shown: boolean; dark: boolean; rt: Runtime }) {
  const invalidate = useRedraw()
  const { x0, y0, x1, y1 } = lot
  const geometry = useMemo(() => lotGeometry(lot), [x0, y0, x1, y1])
  useEffect(() => () => geometry.dispose(), [geometry])
  const mesh = useRef<THREE.Mesh<THREE.BufferGeometry, THREE.MeshBasicMaterial>>(null)
  const fade = useRef(new Spring(shown ? 1 : 0))
  useEffect(() => invalidate())
  useFrame((_, delta) => {
    const moving = fade.current.step(shown ? 1 : 0, Math.min(delta, 0.05), 9), m = mesh.current!
    m.material.opacity = (dark ? 0.09 : 0.3) * fade.current.v * phase(rt.intro, 0, 0.3)
    m.visible = m.material.opacity > 0.004
    if (moving) invalidate()
  })
  return (
    <mesh ref={mesh} geometry={geometry} position-y={-0.02} renderOrder={-2}>
      <meshBasicMaterial color={dark ? 0xe8d9c8 : 0xb9ad94} transparent opacity={0} depthWrite={false} side={THREE.DoubleSide} />
    </mesh>
  )
}
