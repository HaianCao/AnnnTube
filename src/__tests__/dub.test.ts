// The voice over a video: in time with it, silent when it stops.
import { beforeEach, expect, it, vi } from "vitest";
import { Dub } from "../media/dub";

let clock = 0;
let rates: number[] = [];
let said: { start: number; speed: number; length: number; stopped: boolean }[] = [];

class FakeContext {
  constructor(options: { sampleRate: number }) {
    rates.push(options.sampleRate);
  }
  destination = {};
  get currentTime() {
    return clock;
  }
  createGain = () => ({ gain: { value: 1 }, connect: () => undefined });
  createBuffer = (_: number, length: number, rate: number) => ({ duration: length / rate, getChannelData: () => new Float32Array(length) });
  createBufferSource = () => {
    const one = { start: 0, speed: 1, length: 0, stopped: false };
    const node = {
      buffer: { duration: 0 },
      playbackRate: { value: 1 },
      connect: () => undefined,
      start: (at: number) => said.push(Object.assign(one, { start: at, speed: node.playbackRate.value, length: node.buffer.duration })),
      stop: () => void (one.stopped = true),
    };
    return node;
  };
  close = async () => undefined;
}

const media = { paused: false, seeking: false, ended: false, readyState: 4, currentTime: 0, playbackRate: 1 };
const video = media as unknown as HTMLMediaElement;
const second = () => new Int16Array(24000);
const loud = (secs: number) => new Int16Array(24000 * secs).fill(4000);
/** Plays on for `secs`, the dub looking ten times a second. */
function play(dub: Dub, secs: number) {
  for (let i = 0; i < secs * 10; i++) {
    clock += 0.1;
    media.currentTime += 0.1;
    dub.follow(video);
  }
}

beforeEach(() => {
  clock = 100;
  said = [];
  rates = [];
  Object.assign(media, { paused: false, currentTime: 0, playbackRate: 1 });
  vi.stubGlobal("AudioContext", FakeContext);
});

it("says each piece in its time, one after the other", () => {
  const dub = new Dub();
  dub.add(4, 24000, loud(1));
  dub.add(2, 24000, loud(1));
  dub.add(2, 24000, loud(1));
  play(dub, 6);
  expect(said.map((s) => Number(s.start.toFixed(1)))).toEqual([102, 103, 104]);
  play(dub, 2);
  expect(said).toHaveLength(3);
});

it("falls silent with the video and follows it elsewhere", () => {
  const dub = new Dub();
  for (const at of [1, 2, 50]) dub.add(at, 24000, second());
  play(dub, 1.6);
  media.paused = true;
  dub.follow(video);
  expect(said.every((s) => s.stopped)).toBe(true);
  media.paused = false;
  media.currentTime = 49.5;
  play(dub, 1);
  expect(said[said.length - 1].start).toBeCloseTo(clock - (media.currentTime - 50), 1);
  expect(said).toHaveLength(3);
});

it("leaves no hole between pieces, and none for the clocks to open", () => {
  const dub = new Dub();
  for (let i = 0; i < 20; i++) dub.add(2 + i * 0.25, 24000, loud(0.25));
  for (let i = 0; i < 70; i++) {
    clock += 0.1;
    // The video's clock is never as even.
    media.currentTime += i % 2 ? 0.14 : 0.06;
    dub.follow(video);
  }
  expect(said).toHaveLength(20);
  for (let i = 1; i < said.length; i++) expect(said[i].start).toBeCloseTo(said[i - 1].start + 0.25, 6);
});

it("leaves out pauses while it is behind, and drops what is far too late", () => {
  const dub = new Dub();
  play(dub, 10);
  dub.add(1, 24000, loud(1));
  for (const piece of [loud(1), second(), loud(1), second()]) dub.add(8, 24000, piece);
  play(dub, 0.1);
  expect(said).toHaveLength(2);
  expect(said[1].start).toBeCloseTo(said[0].start + 1);
  expect(dub.covers(8.5)).toBe(true);
  expect(dub.covers(20)).toBe(false);
});

it("takes a stretch that comes anew only once", () => {
  const dub = new Dub();
  for (const at of [1, 2, 8]) dub.add(at, 24000, second());
  play(dub, 0.6);
  dub.clear(0.5, 5);
  dub.add(2, 24000, second());
  play(dub, 3);
  // The first had been handed over before; the others are the new ones.
  expect(said.map((s) => Math.round(s.start - 100))).toEqual([1, 2]);
});

it("plays at the rate of the voice, whatever it is", () => {
  const dub = new Dub();
  dub.close();
  expect(rates).toEqual([]);
  dub.add(0, 16000, loud(1));
  dub.add(1, 16000, loud(1));
  expect(rates).toEqual([16000]);
});
