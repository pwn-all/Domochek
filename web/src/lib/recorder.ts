/** Listens until somebody has said something and falls silent. */
export interface Listening { /** Stops now and hands over what there is; null when nothing was said. */ stop: () => void; sound: Promise<Int16Array<ArrayBuffer> | null>; /** How loud it is right now, 0…1. */ level: () => number }

export const RATE = 16_000
const LONGEST_MS = 15_000, SILENCE_MS = 1_100, NOBODY_MS = 6_000

/** Loud enough to be a voice: well above the quietest moment so far, whatever the room sounds like. */
export const isVoice = (loud: number, quiet: number) => loud > Math.max(0.012, quiet * 2.6)

/** `ctx`: Safari starts it only straight from the tap, before anything is waited for. */
export async function listen(ctx: AudioContext): Promise<Listening> {
  let mic: MediaStream | undefined
  try {
    mic = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true, autoGainControl: true } })
    return hearing(ctx, mic)
  } catch (e) {
    mic?.getTracks().forEach((x) => x.stop())
    void ctx.close()
    throw e
  }
}

function hearing(ctx: AudioContext, mic: MediaStream): Listening {
  const meter = ctx.createAnalyser(), frame = new Float32Array(1024), recorder = new MediaRecorder(mic), parts: Blob[] = []
  meter.fftSize = 1024
  ctx.createMediaStreamSource(mic).connect(meter)
  void ctx.resume()
  recorder.start()
  const level = () => {
    meter.getFloatTimeDomainData(frame)
    return Math.sqrt(frame.reduce((sum, x) => sum + x * x, 0) / frame.length)
  }
  const stop = () => { if (recorder.state !== 'inactive') recorder.stop() }
  recorder.ondataavailable = (e) => void parts.push(e.data)
  const began = performance.now()
  let quiet = 1, spoke = 0
  const watch = setInterval(() => {
    const now = performance.now(), loud = level()
    // Nothing at all: the microphone is only waking up, or it leaves out everything but voices.
    if (loud > 0.0002 || now - began > 1000) quiet = Math.min(quiet, loud)
    if (now - began > 250 && isVoice(loud, quiet)) spoke = now
    if (now - began > LONGEST_MS || (spoke ? now - spoke > SILENCE_MS : now - began > NOBODY_MS)) stop()
  }, 60)
  const sound = new Promise<void>((done) => { recorder.onstop = () => done() }).then(async () => {
    clearInterval(watch)
    mic.getTracks().forEach((x) => x.stop())
    try {
      return spoke ? await samples(ctx, new Blob(parts, { type: recorder.mimeType })) : null
    } finally {
      void ctx.close()
    }
  })
  return { stop, sound, level }
}

async function samples(ctx: AudioContext, blob: Blob): Promise<Int16Array<ArrayBuffer>> {
  const whole = await ctx.decodeAudioData(await blob.arrayBuffer())
  const small = new OfflineAudioContext(1, Math.ceil(whole.duration * RATE), RATE), source = small.createBufferSource()
  source.buffer = whole
  source.connect(small.destination)
  source.start()
  return toInt16((await small.startRendering()).getChannelData(0))
}
export const toInt16 = (x: Float32Array) => Int16Array.from(x, (v) => Math.round(Math.max(-1, Math.min(1, v)) * 32767))
