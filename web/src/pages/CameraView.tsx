import { Maximize2, VideoOff, X } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { strings } from '../i18n'
import { request } from '../lib/api'
import type { Device } from '../lib/types'
import { IconButton } from '../ui'

const t = strings({
  en: { full: 'Full screen', close: 'Close', none: 'No picture from this camera', live: 'Live', still: 'Snapshots', image: 'Picture from {name}' },
  ru: { full: 'На весь экран', close: 'Закрыть', none: 'Нет изображения с камеры', live: 'Прямой эфир', still: 'Снимки', image: 'Изображение с {name}' },
})

/** Refreshing stills: light enough for a wall of previews. Stops while off-screen. */
export function Snapshots({ device, every = 3000 }: { device: Device; every?: number }) {
  const ref = useRef<HTMLDivElement>(null)
  const [src, setSrc] = useState<string | null>(null)
  const [failed, setFailed] = useState(false)
  useEffect(() => {
    let live = true, visible = true, timer: ReturnType<typeof setTimeout>, last: string | null = null
    const load = async () => {
      if (visible && !document.hidden) {
        try {
          const res = await fetch(`/api/devices/${device.id}/snapshot`)
          if (!res.ok) throw new Error()
          const next = URL.createObjectURL(await res.blob())
          if (!live) return URL.revokeObjectURL(next)
          setSrc(next)
          setFailed(false)
          if (last) URL.revokeObjectURL(last)
          last = next
        } catch {
          if (live) setFailed(true)
        }
      }
      if (live) timer = setTimeout(load, every)
    }
    void load()
    const o = new IntersectionObserver(([e]) => (visible = e!.isIntersecting))
    o.observe(ref.current!)
    return () => {
      live = false
      clearTimeout(timer)
      o.disconnect()
      if (last) URL.revokeObjectURL(last)
    }
  }, [device.id, every])
  return (
    <div className="shot" ref={ref}>
      {src && <img src={src} alt={t('image', { name: device.name })} />}
      {!src && failed && <p><VideoOff size={22} aria-hidden />{t('none')}</p>}
    </div>
  )
}

export function CameraView({ device }: { device: Device }) {
  const [full, setFull] = useState(false)
  return (
    <div className="camera">
      <Snapshots device={device} />
      <IconButton label={t('full')} onClick={() => setFull(true)}><Maximize2 size={18} /></IconButton>
      {full && <FullCamera device={device} onClose={() => setFull(false)} />}
    </div>
  )
}

/** WebRTC when the hub offers it, stills once a second otherwise. */
export function FullCamera({ device, onClose }: { device: Device; onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null)
  const video = useRef<HTMLVideoElement>(null)
  const [mode, setMode] = useState<'connecting' | 'live' | 'still'>('connecting')
  useEffect(() => dialog.current?.showModal(), [])
  useEffect(() => {
    let open = true
    const pc = new RTCPeerConnection()
    const give = setTimeout(() => open && setMode((m) => (m === 'live' ? m : 'still')), 9000)
    pc.ontrack = (e) => {
      if (video.current && e.streams[0]) video.current.srcObject = e.streams[0]
    }
    pc.addTransceiver('video', { direction: 'recvonly' })
    pc.addTransceiver('audio', { direction: 'recvonly' })
    void (async () => {
      try {
        await pc.setLocalDescription(await pc.createOffer())
        // The hub answers once, so the offer must already contain our addresses.
        await new Promise<void>((r) => {
          if (pc.iceGatheringState === 'complete') return r()
          pc.addEventListener('icegatheringstatechange', () => pc.iceGatheringState === 'complete' && r())
          setTimeout(r, 1200)
        })
        const sdp = await request<string>('POST', `/devices/${device.id}/webrtc`, pc.localDescription!.sdp)
        if (open) await pc.setRemoteDescription({ type: 'answer', sdp })
      } catch {
        if (open) setMode('still')
      }
    })()
    return () => {
      open = false
      clearTimeout(give)
      pc.close()
    }
  }, [device.id])
  return (
    <dialog ref={dialog} className="full-camera" aria-label={device.name} onCancel={(e) => (e.preventDefault(), onClose())}>
      {mode === 'still' ? <Snapshots device={device} every={1000} /> : <video ref={video} autoPlay playsInline muted onPlaying={() => setMode('live')} />}
      <header><span><b>{device.name}</b>{mode !== 'connecting' && <small>{mode === 'live' ? t('live') : t('still')}</small>}{mode === 'connecting' && <i className="spin" />}</span><IconButton label={t('close')} onClick={onClose}><X size={24} /></IconButton></header>
    </dialog>
  )
}
