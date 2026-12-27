// Harness: every catalog model in a grid. ?only=sofa,chair shows just those; ?az=&el= set the camera angles in degrees.
import { OrbitControls } from '@react-three/drei'
import { Canvas } from '@react-three/fiber'
import { createRoot } from 'react-dom/client'
import * as THREE from 'three'
import { CATALOG, type ItemKind } from '../src/lib/catalog'
import { itemModel } from '../src/scene/furniture'

const query = new URLSearchParams(location.search)
const only = query.get('only')?.split(',')
const kinds = (Object.keys(CATALOG) as ItemKind[]).filter((k) => !only || only.includes(k))

const GAP = 0.8
const ROW = only ? Infinity : 17
let x = 0
let z = 0
let rowDepth = 0
let width = 0
const cells = kinds.map((kind) => {
  const { w, d, h } = CATALOG[kind]
  if (x > 0 && x + w > ROW) {
    x = 0
    z += rowDepth + GAP
    rowDepth = 0
  }
  const cell = { kind, w, d, h, x: x + w / 2, z: z + d / 2 }
  x += w + GAP
  rowDepth = Math.max(rowDepth, d)
  width = Math.max(width, x - GAP)
  return cell
})
const depth = z + rowDepth
const height = Math.max(...cells.map((c) => c.h))
const radius = Math.hypot(width, depth, height) / 2

const az = THREE.MathUtils.degToRad(Number(query.get('az') ?? -30))
const el = THREE.MathUtils.degToRad(Number(query.get('el') ?? 35))
const dist = radius * (only ? 2.6 : 3)
const eye: [number, number, number] = [dist * Math.cos(el) * Math.sin(az), height / 2 + dist * Math.sin(el), dist * Math.cos(el) * Math.cos(az)]

const solid = new THREE.MeshLambertMaterial({ vertexColors: true })
const glass = new THREE.MeshLambertMaterial({ color: '#bcd9e6', transparent: true, opacity: 0.35, depthWrite: false })
const marker = new THREE.MeshBasicMaterial({ color: '#3b4747' })

function Catalog() {
  return (
    <Canvas shadows camera={{ position: eye, fov: 30, near: 0.1, far: 500 }}>
      <color attach="background" args={['#dfe6e2']} />
      <hemisphereLight args={['#ffffff', '#b9c2bd', 1.5]} />
      <directionalLight
        position={[-radius, radius * 2, radius]}
        intensity={2.2}
        castShadow
        shadow-mapSize={[4096, 4096]}
        shadow-camera-left={-radius}
        shadow-camera-right={radius}
        shadow-camera-top={radius}
        shadow-camera-bottom={-radius}
        shadow-camera-far={radius * 5}
        shadow-bias={-0.0002}
        shadow-normalBias={0.03}
      />
      <mesh rotation-x={-Math.PI / 2} receiveShadow>
        <planeGeometry args={[400, 400]} />
        <meshLambertMaterial color="#dfe6e2" />
      </mesh>
      <group position={[-width / 2, 0, -depth / 2]}>
        {cells.map((c) => {
          const model = itemModel(c.kind, c.w, c.d, c.h)
          return (
            <group key={c.kind} position={[c.x, 0, c.z]}>
              <mesh geometry={model.solid} material={solid} castShadow receiveShadow />
              {model.glass && <mesh geometry={model.glass} material={glass} />}
              <mesh position={[0, 0.005, c.d / 2 + 0.2]} rotation-x={-Math.PI / 2} material={marker}>
                <circleGeometry args={[0.1, 3, -Math.PI / 2]} />
              </mesh>
            </group>
          )
        })}
      </group>
      <OrbitControls makeDefault target={[0, height / 2, 0]} />
    </Canvas>
  )
}

createRoot(document.getElementById('root')!).render(<Catalog />)
