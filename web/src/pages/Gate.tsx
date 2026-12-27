// The frame of the first-run setup and of the sign-in page: Material 3 Expressive shapes, a wavy progress line and a live 3D house.
import { motion } from 'motion/react'
import { Component, lazy, Suspense, type ReactNode } from 'react'
import { useDark } from '../lib/theme'
import type { Home } from '../lib/types'
import { useWide } from '../ui'
import './gate.css'

const HouseScene = lazy(() => import('../scene/HouseScene'))
const bouncy = { type: 'spring', stiffness: 420, damping: 22 } as const

/** Every outline has the same number of points, so any shape can turn into any other. */
const outline = (bumps: number, depth: number) =>
  'M' + Array.from({ length: 90 }, (_, i) => {
    const a = (i / 90) * 2 * Math.PI, r = 48 * (1 - depth + depth * Math.cos(bumps * a))
    return `${(50 + r * Math.cos(a)).toFixed(2)} ${(50 + r * Math.sin(a)).toFixed(2)}`
  }).join('L') + 'Z'

/** A circle that becomes a scalloped cookie when `on`. */
export const Shape = ({ on, bumps = 8, children }: { on?: boolean; bumps?: number; children?: ReactNode }) => (
  <span className="shape" data-on={on || undefined}>
    <motion.svg viewBox="0 0 100 100" aria-hidden initial={false} animate={{ rotate: on ? 360 / bumps : 0 }} transition={bouncy}>
      <motion.path initial={false} animate={{ d: outline(bumps, on ? 0.09 : 0) }} transition={bouncy} />
    </motion.svg>
    {children}
  </span>
)

export const Wave = ({ value, label }: { value: number; label: string }) => (
  <div className="wave" role="img" aria-label={label} style={{ '--p': value } as React.CSSProperties}><i /><i /></div>
)

/** Setup must work without WebGL too: then the picture is left out. */
class Optional extends Component<{ fallback: ReactNode; children: ReactNode }, { failed: boolean }> {
  override state = { failed: false }
  static getDerivedStateFromError() {
    return { failed: true }
  }
  override render() {
    return this.state.failed ? this.props.fallback : this.props.children
  }
}

const nothing = () => {}

export function HousePreview({ home, sun, fallback }: { home: Home; sun: { azimuth: number; altitude: number }; fallback: ReactNode }) {
  const dark = useDark()
  const wide = useWide('(min-width: 760px)'), gap = wide ? 44 : 10
  return (
    <Optional fallback={fallback}>
      <Suspense fallback={fallback}>
        <HouseScene home={home} devices={{}} mode="normal" levelId={null} exploded={false} showcase sun={sun} dark={dark} selected={null} editing={false} placing={null} inset={{ top: gap, right: gap, bottom: gap, left: gap }} onSelect={nothing} onPlace={nothing} onMoveItem={nothing} onMovePlacement={nothing} />
      </Suspense>
    </Optional>
  )
}

export function Gate({ step, stage, head, actions, children }: { step: string; stage: ReactNode; head?: ReactNode; actions: ReactNode; children: ReactNode }) {
  return (
    <div className="gate" data-step={step}>
      <div className="gate-stage" aria-hidden>{stage}</div>
      <main className="gate-sheet">
        <header>{head}</header>
        <div className="gate-body">{children}</div>
        <footer>{actions}</footer>
      </main>
    </div>
  )
}
