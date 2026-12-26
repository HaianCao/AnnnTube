import { remoteProxyUrl, upsertMediaMeta } from "../api";
import { detailsForStorage } from "../mediaFormat";
import type { RemoteStreamInfo } from "../types";
import type { MediaKind } from "./adapter";

export interface Streams {
  src: string;
  audioSrc?: string;
}

/** An address of `info` as the player reaches it, through the app's server. */
export const proxied = (info: RemoteStreamInfo, url: string) =>
  remoteProxyUrl(url, info.referer, info.user_agent, info.stream_session);

/** What the player plays of an online video that was looked up. */
export async function streamsOf(info: RemoteStreamInfo): Promise<Streams> {
  return {
    src: await proxied(info, info.stream_url),
    audioSrc: info.audio_url ? await proxied(info, info.audio_url) : undefined,
  };
}

/** Saves what the history and recommendations show and read of an online
 * video, under `uri`. */
export function rememberOnline(info: RemoteStreamInfo, uri: string, title: string, kind?: MediaKind): void {
  void upsertMediaMeta(
    uri,
    info.plugin_id,
    title,
    info.thumbnail,
    info.duration,
    undefined,
    undefined,
    undefined,
    detailsForStorage(info),
    kind,
  ).catch(() => undefined);
}
