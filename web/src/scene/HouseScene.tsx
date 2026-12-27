// The house as the interface: draws `home` + `devices`, reports taps and drags. Owns no data.
import { Canvas, useThree } from '@react-three/fiber'
import { useEffect, useMemo, useRef } from 'react'
import * as THREE from 'three'
import type { Device, DeviceKind, Id, Level } from '../lib/types'
import type { HouseSceneProps } from './api'
import { houseWalls, type Floor } from '../lib/geometry'
import { energyNodes } from './energy'
import { Ticker } from './Activity'
import { Dangers } from './Dangers'
import { Energy } from './Energy'
import { Glow } from './Glow'
import { Lamps } from './Lamps'
import { ACCENT, LevelView } from './LevelView'
import { alerts, Overlay, Projector } from './Overlay'
import { Pointer } from './Pointer'
import { centre, middleOf, Rig, type View } from './Rig'
import { carries, Roofs } from './Roofs'
import { buried, roofs, roofTop, settleOnRoofs } from './roof'
import { createRuntime, CUT_HEIGHT, EXPLODE_GAP, OPEN_CUT, useRedraw, type Runtime } from './runtime'
import { contoursOf, MODE_KINDS, t } from './scales'
import './scene.css'
import { Sky } from './Sky'
import { Yard } from './Yard'
import { cloudiness, Weather } from './Weather'
import { lotOf, onlyFenced, type Lot } from './yard'

/** Advances the build-up once and labels the canvas for assistive technology. */
function Stage({ rt, label, shoot }: { rt: Runtime; label: string; shoot: HouseSceneProps['shoot'] }) {
  const gl = useThree((s) => s.gl), scene = useThree((s) => s.scene), camera = useThree((s) => s.camera), invalidate = useRedraw()
  useEffect(() => {
    if (!shoot) return
    shoot.current = () => {
      const from = gl.domElement, copy = document.createElement('canvas')
      copy.width = from.width
      copy.height = from.height
      // What was drawn earlier may be gone from the canvas already.
      gl.render(scene, camera)
      copy.getContext('2d')!.drawImage(from, 0, 0)
      return copy
    }
    return () => void (shoot.current = null)
  }, [gl, scene, camera, shoot])
  useEffect(() => {
    gl.domElement.setAttribute('role', 'img')
    gl.domElement.setAttribute('aria-label', label)
  }, [gl, label])
  useEffect(() => {
    if (rt.intro >= 1) return
    let frame = 0, last = performance.now()
    const tick = (now: number) => {
      // Slow frames stretch the build-up instead of skipping it.
      rt.intro = Math.min(1, rt.intro + Math.min(now - last, 50) / 1900)
      last = now
      invalidate()
      if (rt.intro < 1) frame = requestAnimationFrame(tick)
    }
    frame = requestAnimationFrame(tick)
    return () => cancelAnimationFrame(frame)
  }, [rt, invalidate])
  return null
}

/** Something down there raises an alarm, or a camera has just taken a photo. */
const alarmed = (l: Level, devices: Record<Id, Device>, caught: HouseSceneProps['caught']) =>
  l.placements.some((p) => { const d = devices[p.deviceId ?? '']; return alerts(p.kind, d) || (!!d?.online && !!caught?.[d.id]) })

/** What a roof has to carry to stay in the picture while the floors are apart. */
const ABOVE: Record<HouseSceneProps['mode'], readonly DeviceKind[]> = { ...MODE_KINDS, normal: [], energy: ['solar'] }

export default function HouseScene(props: HouseSceneProps) {
  const { devices, mode, levelId, focus, look = null, sun, dark, selected, inset } = props
  const rt = (useRef<Runtime>(null).current ??= createRuntime())
  const roofList = useMemo(() => roofs(props.home), [props.home])
  const home = useMemo(() => settleOnRoofs(props.home, roofList), [props.home, roofList])
  // Grounds without a house have no floor to look into.
  const open = home.levels.findIndex((l) => l.id === levelId && !onlyFenced(l))
  const exploded = props.exploded && open < 0
  const lift = (i: number) => (exploded ? i * EXPLODE_GAP - Math.min(0, home.levels[0]?.elevation ?? 0) : 0)
  const lot = useMemo(() => lotOf(home), [home])
  // Opened floors would let the rain in, and while a place is being chosen nothing may cover the roof.
  const outside = !!lot && open < 0 && !exploded && !props.placing && !props.editing, clouds = outside ? cloudiness(props.weather) : 0
  const anchor = selected?.type === 'placement' ? home.levels.flatMap((l) => l.placements).find((p) => p.id === selected.id)?.anchor : undefined
  // Under the ceiling there is nothing for a glow to lie on.
  const glowing = selected && selected.type !== 'room' && !(anchor?.type === 'point' && !anchor.on && anchor.height > 1.4) ? selected.id : null
  const energy = useMemo(() => energyNodes(home, devices, roofList), [home, devices, roofList])

  // The energy view starts at the panels, and the camera on the roof guards the house: such a roof hangs over the lifted floors like one more of them.
  const above = ABOVE[mode]
  const panels = useMemo(() => roofList.some((_, i) => carries(home, roofList, i, above)), [home, roofList, above])

  // Extent of the walls, for framing the camera, the shadows and the pan limits. Kept by value: moving a chair must not re-frame the view.
  const walls = home.levels.flatMap((l, i) => houseWalls(l.walls).flatMap((w) => [w.a, w.b].map((p) => [p.x, p.y, l.elevation, l.elevation + l.height + i * EXPLODE_GAP] as const)))
  const span = (pick: (p: (typeof walls)[number]) => number, fallback: [number, number]) =>
    walls.length ? [Math.min(...walls.map(pick)), Math.max(...walls.map(pick))] : fallback
  const top = Math.max(2.5, ...roofList.map(roofTop), ...home.levels.map((l) => l.elevation + l.height))
  const room = focus && open >= 0 ? contoursOf(home.levels[open]!).find((c) => c.id === focus) : undefined
  /** Walls stand whole round a room or a thing that is looked at, and only those in the way are lowered. */
  const whole = !props.still && open >= 0 && !!(room || look)
  const frameKey = JSON.stringify([span((p) => p[0], lot ? [lot.x0, lot.x1] : [-4, 4]), span((p) => p[1], lot ? [lot.y0, lot.y1] : [-4, 4]), [Math.min(0, ...walls.map((p) => p[2])), Math.max(3, ...walls.map((p) => p[3]))], top, home.levels.map((l) => [l.elevation, l.height]), room ? { polygon: room.polygon, holes: room.holes } : null, lot, panels ? lift(home.levels.length) : null])
  const { view, bounds, center, radius } = useMemo(() => {
    const [[x0, x1], [z0, z1], [y0, y1], top, floors, room, lot, raised] = JSON.parse(frameKey) as [[number, number], [number, number], [number, number], number, [number, number][], Floor | null, Lot | null, number | null]
    const elevations = floors.map((f) => f[0])
    const center = new THREE.Vector3((x0 + x1) / 2, 0, (z0 + z1) / 2), plan = Math.hypot(x1 - x0, z1 - z0) / 2
    const base = Math.max(0, y0), roofless = (elevations.at(-1) ?? 0) - Math.min(0, elevations[0] ?? 0) + (elevations.length - 1) * EXPLODE_GAP + CUT_HEIGHT
    const height = !exploded ? top : raised === null ? roofless : top + raised
    // A card is small: there the house comes closer and the yard runs off its edges.
    const all = props.still ? null : lot, yard = all ? Math.hypot(all.x1 - all.x0, all.y1 - all.y0) * 0.47 : plan + 0.6
    // Nobody turns the picture on a card, so there it is the whole room that is in the middle.
    const mid = room && (props.still ? middleOf : centre)(room), wide = room ? 2 * Math.max(...room.polygon.map((p) => Math.hypot(p.x - mid!.x, p.y - mid!.y))) : 0
    const view: View = mid
      // In its card a room is looked into from above; on the whole screen from the side, up to the top of its walls.
      ? props.still ? { target: new THREE.Vector3(mid.x, elevations[open]! + 0.3, mid.y), radius: wide / 2 + 0.2, polar: 0.56 } : { target: new THREE.Vector3(mid.x, elevations[open]! + floors[open]![1] * 0.4, mid.y), radius: Math.hypot(wide, floors[open]![1]) / 2, polar: 0.88 }
      : open >= 0
      ? { target: center.clone().setY(elevations[open]! + 0.4), radius: plan + 0.6, polar: 0.6 }
      : { target: (all ? new THREE.Vector3((all.x0 + all.x1) / 2, 0, (all.y0 + all.y1) / 2) : center.clone()).setY((base + height) / 2 - (exploded ? 0 : 0.4)), radius: Math.hypot(yard, (height - base) / 2), polar: exploded ? 0.98 : 1.14 }
    const bounds = new THREE.Box3(new THREE.Vector3(Math.min(x0 - 5, lot?.x0 ?? 0), 0, Math.min(z0 - 5, lot?.y0 ?? 0)), new THREE.Vector3(Math.max(x1 + 5, lot?.x1 ?? 0), y1, Math.max(z1 + 5, lot?.y1 ?? 0)))
    // A cellar and a lifted roof lie outside, and a target the camera may not reach would keep it moving for ever.
    bounds.expandByPoint(view.target)
    return { view, bounds, center, radius: Math.max(plan + 6, lot ? Math.hypot(Math.max(lot.x1 - center.x, center.x - lot.x0), Math.max(lot.y1 - center.z, center.z - lot.y0)) : 0) }
  }, [frameKey, open, exploded, props.still])

  const cls = ['mh-scene', dark && 'is-dark', props.placing && 'is-placing', props.editing && !props.placing && 'is-editing'].filter(Boolean).join(' ')
  return (
    <div className={cls}>
      <Canvas
        // Far: on a narrow screen a fenced property is seen from more than half a kilometre away.
        frameloop="demand" shadows="percentage" dpr={[1, 1.75]} camera={{ fov: 30, near: 0.2, far: 5000 }} gl={{ antialias: true, alpha: true }}
        onCreated={({ gl }) => {
          gl.toneMapping = THREE.NeutralToneMapping
          // See useRedraw: the shadow map follows the scene, not the camera.
          gl.shadowMap.autoUpdate = false
        }}
      >
        <Stage rt={rt} label={`${t('canvas')}: ${home.name}`} shoot={props.shoot} />
        <Sky sun={sun} northDeg={home.northDeg} clouds={clouds} center={center} radius={radius} lot={lot} grounded={(home.levels[open]?.elevation ?? 0) >= 0} dark={dark} rt={rt} />
        {lot && <Yard lot={lot} shown={open < 0} dark={dark} rt={rt} />}
        {lot && props.weather !== undefined && <Weather now={props.weather} lot={lot} top={top} view={view} low={props.still} northDeg={home.northDeg} shown={outside} dark={dark} rt={rt} />}
        {home.levels.map((level, i) => (
          <LevelView
            key={level.id} home={home} level={level} index={i} devices={devices} mode={mode} selected={selected} roofList={roofList} rt={rt} onDark={dark} outdoors={open < 0 || !lot}
            shown={(open < 0 || i <= open) && (exploded || i === open || !buried(level) || (open >= 0 ? buried(home.levels[open]!) : alarmed(level, devices, props.caught)))} near={i === open} focus={whole ? (look?.room ?? focus ?? null) : null} cut={i === open ? (whole ? null : OPEN_CUT) : exploded ? CUT_HEIGHT : null} closed={open < 0 && !exploded} y={level.elevation + lift(i)}
          />
        ))}
        <Roofs home={home} roofList={roofList} open={open} exploded={exploded} lift={(l) => lift(l + 1)} kinds={above} rt={rt} onDark={dark} />
        <Ticker rt={rt} />
        <Lamps home={home} devices={devices} roofList={roofList} closed={open < 0 && !exploded} rt={rt} />
        <Dangers home={home} devices={devices} roofList={roofList} closed={open < 0 && !exploded} dark={dark} rt={rt} />
        <Energy home={home} devices={devices} roofList={roofList} nodes={energy.nodes} hub={energy.hub} demand={energy.demand} loose={energy.loose} mode={mode} quiet={!!props.placing || props.editing} dark={dark} rt={rt} />
        <Glow id={glowing} wall={anchor?.type === 'wall'} color={dark ? ACCENT.dark : ACCENT.light} rt={rt} />
        <Rig view={view} look={look} room={whole && room ? centre(room) : null} bounds={bounds} inset={inset} turning={props.showcase} still={props.still} jump={props.jump} rt={rt} />
        <Pointer {...props} levelId={open < 0 ? null : levelId} home={home} roofList={roofList} closed={open < 0 && !exploded} whole={whole} onDark={dark} rt={rt} />
        <Projector rt={rt} levels={home.levels} closed={open < 0 && !exploded} placing={!!props.placing} calm={mode === 'normal'} />
      </Canvas>
      <Overlay home={home} devices={devices} mode={mode} selected={selected} levelId={open < 0 ? null : levelId} near={look?.id} only={whole ? (focus ?? look?.id) : props.still ? focus : null} exploded={exploded} placing={props.placing} energy={energy} roofList={roofList} caught={props.caught} onCaught={props.onCaught} rt={rt} />
    </div>
  )
}
