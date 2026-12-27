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
    let live = true, visible = true, timer: ReturnType<typeof setTimeout> | undefined, last: string | null = null, taken = 0, busy = false
    const load = async () => {
      clearTimeout(timer)
      if (busy) return
      busy = true
      if (visible && !document.hidden) {
        try {
          const res = await fetch(`/api/devices/${device.id}/snapshot`, { signal: AbortSignal.timeout(15_000) })
          if (!res.ok) throw new Error()
          const next = URL.createObjectURL(await res.blob())
          if (!live) return URL.revokeObjectURL(next)
          setSrc(next)
          setFailed(false)
          if (last) URL.revokeObjectURL(last)
          last = next
          taken = Date.now()
        } catch {
          // One picture may get lost. After that, or after the page was in the background, it would be passed off as what is there now.
          if (live && (!last || Date.now() - taken > 15_000)) setFailed(true), setSrc(null)
        }
      }
      busy = false
      if (live) timer = setTimeout(load, every)
    }
    void load()
    // Nobody looked for a while: what stood in the drive then is not what stands there now.
    const back = () => { if (visible && !document.hidden && last && Date.now() - taken > 15_000) setSrc(null), void load() }
    const o = new IntersectionObserver(([e]) => { visible = e!.isIntersecting; back() })
    o.observe(ref.current!)
    document.addEventListener('visibilitychange', back)
    return () => {
      live = false
      clearTimeout(timer)
      o.disconnect()
      document.removeEventListener('visibilitychange', back)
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
  const patience = useRef<ReturnType<typeof setTimeout>>(undefined)
  useEffect(() => dialog.current?.showModal(), [])
  useEffect(() => {
    // Some browsers have it switched off, such as those in lockdown mode.
    if (!window.RTCPeerConnection) return setMode('still')
    let open = true
    const pc = new RTCPeerConnection()
    // Stills need no connection: go2rtc would send the video all the same.
    const still = () => { pc.close(); if (open) setMode('still') }
    const wait = () => { clearTimeout(patience.current); patience.current = setTimeout(still, 9000) }
    wait()
    pc.ontrack = (e) => {
      if (video.current && e.streams[0]) video.current.srcObject = e.streams[0]
      // Nothing comes any more: a picture that stands still must not be called live.
      if (e.track.kind === 'video') Object.assign(e.track, { onmute: wait, onended: still, onunmute: () => { if (video.current && video.current.readyState > 1) clearTimeout(patience.current) } })
    }
    pc.onconnectionstatechange = () => { if (pc.connectionState === 'failed') still() }
    void (async () => {
      try {
        pc.addTransceiver('video', { direction: 'recvonly' })
        pc.addTransceiver('audio', { direction: 'recvonly' })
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
        still()
      }
    })()
    return () => {
      open = false
      clearTimeout(patience.current)
      pc.close()
    }
  }, [device.id])
  // Sound alone is no picture.
  const picture = () => { if (video.current?.videoWidth) (clearTimeout(patience.current), setMode('live')) }
  return (
    <dialog ref={dialog} className="full-camera" aria-label={device.name} onCancel={(e) => (e.preventDefault(), onClose())}>
      {mode === 'still' ? <Snapshots device={device} every={1000} /> : <video ref={video} autoPlay playsInline muted onPlaying={picture} onTimeUpdate={() => mode === 'connecting' && picture()} />}
      <header><span><b>{device.name}</b>{mode !== 'connecting' && <small>{mode === 'live' ? t('live') : t('still')}</small>}{mode === 'connecting' && <i className="spin" />}</span><IconButton label={t('close')} onClick={onClose}><X size={24} /></IconButton></header>
    </dialog>
  )
}
