// The sound of what plays, as it is heard. By it the core finds the place of
// the player in a live stream, which it reads a second time.

const RATE = 16000;
/** A quarter of a second. */
const SAMPLES = 4096;

type Capturing = HTMLMediaElement & { captureStream?: () => MediaStream };

const base64 = (pcm: Int16Array) => String.fromCharCode(...new Uint8Array(pcm.buffer));

/** Gives `onSound` the sound of `media` as 16 kHz mono PCM in base64, and
 * where it began. Neither the volume nor muting changes it. Returns how to
 * stop, or null where the web view cannot do this. */
export function tapSound(media: HTMLMediaElement, onSound: (at: number, pcm: string) => void): (() => void) | null {
  const stream = (media as Capturing).captureStream?.();
  if (!stream) return null;
  const context = new AudioContext({ sampleRate: RATE });
  const tap = context.createScriptProcessor(SAMPLES, 1, 1);
  tap.onaudioprocess = (e) => {
    if (media.paused) return;
    const pcm = Int16Array.from(e.inputBuffer.getChannelData(0), (s) => Math.max(-1, Math.min(1, s)) * 32767);
    onSound(Math.max(0, media.currentTime - SAMPLES / RATE), btoa(base64(pcm)));
  };
  // It runs only while connected; what it gives out is silence.
  tap.connect(context.destination);
  let source: MediaStreamAudioSourceNode | null = null;
  const listen = () => {
    // Only the sound: copying the picture would cost for nothing.
    for (const track of stream.getVideoTracks()) track.stop();
    const sound = stream.getAudioTracks().filter((t) => t.readyState === "live");
    if (sound.length === 0) return;
    source?.disconnect();
    source = context.createMediaStreamSource(new MediaStream(sound.slice(-1)));
    source.connect(tap);
  };
  stream.addEventListener("addtrack", listen);
  listen();
  return () => {
    stream.removeEventListener("addtrack", listen);
    for (const track of stream.getTracks()) track.stop();
    tap.onaudioprocess = null;
    void context.close();
  };
}
