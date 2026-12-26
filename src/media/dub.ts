// The voice of a translation, played over the video in time with it.

/** Seconds of voice handed to the sound card ahead of time: more than a
 * second, which is how seldom a window behind others gets to run. */
const AHEAD = 1.5;
/** The clocks of the video and the sound card differ by less than this. A hole
 * so short is none: filling it keeps the voice in one piece. */
const HOLE = 0.25;
/** What is this late is not worth saying any more. */
const TOO_LATE = 6;
/** This much behind, pauses are left out until it is not. */
const BEHIND = 0.4;
/** Nobody speaks in a piece no louder than this, of 32768. */
const SILENCE = 150;
/** Voice this near is being heard, or about to be. */
const NEAR = 1;
/** Voice this long past is forgotten; the core makes it again when needed
 * (VOICE_BEHIND in captions/session.rs, which must stay smaller). */
const KEPT = 95;
/** The video went elsewhere when it is this far from where it should be. */
const JUMP = 0.7;

interface Clip {
  at: number;
  rate: number;
  pcm: Int16Array;
}

export const pcmOf = (base64: string): Int16Array => {
  const bytes = Uint8Array.from(atob(base64), (c) => c.charCodeAt(0));
  return new Int16Array(bytes.buffer, 0, bytes.length >> 1);
};

export class Dub {
  /** Opened with the first piece, at its rate, or each would be resampled by
   * itself and click where it meets the next. */
  private out: { context: AudioContext; gain: GainNode } | null = null;
  private loudness = 1;
  /** Whether it has looked where the video is since then. */
  private begun = false;
  private clips: Clip[] = [];
  /** The first clip not handed over yet. */
  private next = 0;
  /** When what was handed over ends, on the clock of `context`. */
  private until = 0;
  private playing = new Set<AudioBufferSourceNode>();
  private last: { at: number; clock: number; rate: number } | null = null;

  set volume(v: number) {
    this.loudness = v;
    if (this.out) this.out.gain.gain.value = v;
  }

  private open(sampleRate: number) {
    const context = new AudioContext({ sampleRate });
    const gain = context.createGain();
    gain.gain.value = this.loudness;
    gain.connect(context.destination);
    return { context, gain };
  }

  add(at: number, rate: number, pcm: Int16Array) {
    if (pcm.length === 0) return;
    this.out ??= this.open(rate);
    let i = this.clips.length;
    while (i > 0 && this.clips[i - 1].at > at) i--;
    this.clips.splice(i, 0, { at, rate, pcm });
    if (i < this.next) this.next++;
  }

  /** Forgets the voice from `from` up to `to`: it comes anew. */
  clear(from: number, to: number) {
    const before = this.clips.slice(0, this.next);
    const gone = (c: Clip) => c.at >= from && c.at < to;
    this.next -= before.filter(gone).length;
    this.clips = this.clips.filter((c) => !gone(c));
  }

  /** Keeps up with `media`; called a few times a second. */
  follow(media: HTMLMediaElement | null) {
    if (!this.out || !media || media.paused || media.seeking || media.ended || media.readyState < 3) {
      this.hush();
      return;
    }
    const at = media.currentTime;
    const rate = media.playbackRate;
    const clock = this.out.context.currentTime;
    const { last } = this;
    if (!this.begun) {
      // The first piece may be late: it is still said.
      this.begun = true;
    } else if (!last || last.rate !== rate || Math.abs(at - last.at - (clock - last.clock) * rate) > JUMP) {
      this.hush();
      this.next = this.clips.findIndex((c) => c.at >= at - 0.3);
      if (this.next < 0) this.next = this.clips.length;
    }
    this.last = { at, clock, rate };
    const old = this.clips.findIndex((c) => c.at >= at - KEPT);
    if (old > 0 && old <= this.next) {
      this.clips.splice(0, old);
      this.next -= old;
    }
    for (; this.next < this.clips.length && this.clips[this.next].at <= at + AHEAD * rate; this.next++) {
      const clip = this.clips[this.next];
      if (at - clip.at <= TOO_LATE) this.say(this.out, clip, clock + (clip.at - at) / rate, clock, rate);
    }
  }

  /** Whether the voice has something for this moment. */
  covers(at: number): boolean {
    return this.clips.some((c) => c.at < at + NEAR && c.at + c.pcm.length / c.rate > at - NEAR);
  }

  private say({ context, gain }: NonNullable<Dub["out"]>, clip: Clip, due: number, clock: number, rate: number) {
    const start = due - this.until < HOLE ? Math.max(this.until, clock) : Math.max(due, clock);
    if (start - due > BEHIND && clip.pcm.every((s) => Math.abs(s) <= SILENCE)) return;
    const buffer = context.createBuffer(1, clip.pcm.length, clip.rate);
    const samples = buffer.getChannelData(0);
    for (let i = 0; i < samples.length; i++) samples[i] = clip.pcm[i] / 32768;
    const node = context.createBufferSource();
    node.buffer = buffer;
    node.playbackRate.value = rate;
    node.connect(gain);
    node.onended = () => this.playing.delete(node);
    node.start(start);
    this.playing.add(node);
    this.until = start + buffer.duration / rate;
  }

  private hush() {
    for (const node of this.playing) node.stop();
    this.playing.clear();
    this.until = 0;
    this.last = null;
  }

  close() {
    this.hush();
    void this.out?.context.close();
  }
}
