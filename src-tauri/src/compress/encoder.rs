//! Which AV1 encoder this machine has, and the ffmpeg arguments for it.

use crate::utils::{ffmpeg_path, silent_cmd};
use std::process::Stdio;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Av1Encoder {
    Nvenc,
    Amf,
    Qsv,
    D3d12va,
    SvtAv1,
    Libaom,
}

static DETECTED_ENCODER: OnceLock<Av1Encoder> = OnceLock::new();

fn probe_av1_encoder(name: &str) -> bool {
    let mut cmd = silent_cmd(ffmpeg_path());
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=black:s=256x256:d=0.1",
        "-frames:v",
        "1",
        "-c:v",
        name,
        "-f",
        "null",
        "-",
    ])
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    matches!(cmd.status(), Ok(s) if s.success())
}

pub(super) fn detect_av1_encoder() -> Av1Encoder {
    *DETECTED_ENCODER.get_or_init(|| {
        let candidates = [
            ("av1_nvenc", Av1Encoder::Nvenc),
            ("av1_amf", Av1Encoder::Amf),
            ("av1_qsv", Av1Encoder::Qsv),
            ("av1_d3d12va", Av1Encoder::D3d12va),
            ("libsvtav1", Av1Encoder::SvtAv1),
        ];
        for (name, kind) in candidates {
            if probe_av1_encoder(name) {
                return kind;
            }
        }
        Av1Encoder::Libaom
    })
}

/// AMD's AV1 encoder pads the frame to a width that is a multiple of 64 and a
/// height that is a multiple of 16, and only marks the padding as cropped in the
/// bitstream. Browsers (and so the player) ignore that mark and show it as a black
/// strip: 720x1280 came out 768 wide. Scale to aligned sizes first instead; the
/// pixel aspect ratio is adjusted so the picture keeps its shape (sources without
/// one are treated as square pixels).
pub(super) fn video_filter(encoder: Av1Encoder) -> Option<&'static str> {
    match encoder {
        Av1Encoder::Amf => Some(
            "setsar=if(gt(sar\\,0)\\,sar\\,1),\
             scale=w=max(64\\,trunc(iw/64)*64):h=max(16\\,round(ih/16)*16):flags=lanczos",
        ),
        _ => None,
    }
}

pub(super) fn encoder_args(encoder: Av1Encoder, bitrate_kbps: u32) -> Vec<String> {
    let b = format!("{bitrate_kbps}k");
    let max_b = format!("{}k", (bitrate_kbps as f64 * 1.5) as u32);
    let buf = format!("{}k", bitrate_kbps * 2);
    match encoder {
        Av1Encoder::Nvenc => vec![
            "-c:v",
            "av1_nvenc",
            "-preset",
            "p5",
            "-rc",
            "vbr",
            "-b:v",
            &b,
            "-maxrate",
            &max_b,
            "-bufsize",
            &buf,
        ],
        Av1Encoder::Amf => vec![
            "-c:v",
            "av1_amf",
            "-quality",
            "quality",
            "-rc",
            "hqvbr",
            "-b:v",
            &b,
            "-maxrate",
            &max_b,
            "-bufsize",
            &buf,
            "-preanalysis",
            "true",
            "-pa_lookahead_buffer_depth",
            "16",
            "-pa_caq_strength",
            "medium",
            "-pa_static_scene_detection_enable",
            "true",
        ],
        Av1Encoder::Qsv => vec![
            "-c:v", "av1_qsv", "-preset", "medium", "-b:v", &b, "-maxrate", &max_b, "-bufsize",
            &buf,
        ],
        Av1Encoder::D3d12va => vec![
            "-c:v",
            "av1_d3d12va",
            "-b:v",
            &b,
            "-maxrate",
            &max_b,
            "-bufsize",
            &buf,
        ],
        Av1Encoder::SvtAv1 => vec![
            "-c:v",
            "libsvtav1",
            "-preset",
            "8",
            "-b:v",
            &b,
            "-maxrate",
            &max_b,
        ],
        Av1Encoder::Libaom => vec![
            "-c:v",
            "libaom-av1",
            "-cpu-used",
            "6",
            "-row-mt",
            "1",
            "-tiles",
            "2x2",
            "-b:v",
            &b,
        ],
    }
    .into_iter()
    .map(String::from)
    .collect()
}

pub(super) fn target_bitrate_kbps(preset: &str, width: u32, height: u32) -> u32 {
    let scale = (width as f64 * height as f64) / (1280.0 * 720.0);
    let base = match preset {
        "light" => 400.0,
        "quality" => 1350.0,
        _ => 750.0,
    };
    (base * scale).clamp(150.0, 4000.0) as u32
}

/// Takes every audio track of the source, given their codecs: those an MP4 can
/// hold as they are, the others re-encoded to AAC. One ffmpeg does not know
/// (an empty name) cannot be read, so it is left out.
pub(super) fn audio_args(tracks: &[String]) -> Vec<String> {
    let mut args = Vec::new();
    let known = tracks.iter().enumerate().filter(|(_, c)| !c.is_empty());
    for (n, (track, codec)) in known.enumerate() {
        args.extend(["-map".into(), format!("0:a:{track}"), format!("-c:a:{n}")]);
        match codec.as_str() {
            "aac" | "mp3" | "opus" | "ac3" | "eac3" | "flac" | "alac" => args.push("copy".into()),
            _ => args.extend(["aac".into(), format!("-b:a:{n}"), "160k".into()]),
        }
    }
    args
}

/// Which subtitle tracks, by number, an MP4 can hold: the ones made of text.
/// The others (`false` in the pair) are pictures, as on DVD and Blu-ray.
pub(super) fn text_subtitles(tracks: &[String]) -> (Vec<usize>, bool) {
    let text: Vec<usize> = tracks
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            matches!(
                c.as_str(),
                "subrip" | "ass" | "ssa" | "webvtt" | "mov_text" | "text"
            )
        })
        .map(|(n, _)| n)
        .collect();
    let all = text.len() == tracks.len();
    (text, all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amf_output_is_scaled_to_aligned_sizes() {
        assert_eq!(
            video_filter(Av1Encoder::Amf),
            Some(
                "setsar=if(gt(sar\\,0)\\,sar\\,1),scale=w=max(64\\,trunc(iw/64)*64):h=max(16\\,round(ih/16)*16):flags=lanczos"
            )
        );
        assert_eq!(video_filter(Av1Encoder::SvtAv1), None);
    }

    #[test]
    fn audio_is_copied_only_when_mp4_can_hold_it() {
        let args = |codecs: &[&str]| {
            let tracks: Vec<String> = codecs.iter().map(|c| c.to_string()).collect();
            audio_args(&tracks).join(" ")
        };
        assert_eq!(args(&["aac"]), "-map 0:a:0 -c:a:0 copy");
        assert_eq!(args(&["vorbis"]), "-map 0:a:0 -c:a:0 aac -b:a:0 160k");
        assert_eq!(
            args(&["opus", "", "pcm_s16le"]),
            "-map 0:a:0 -c:a:0 copy -map 0:a:2 -c:a:1 aac -b:a:1 160k",
            "every track that can be read"
        );
        assert_eq!(args(&[]), "");
    }

    #[test]
    fn only_text_subtitles_fit_in_an_mp4() {
        let subs = |codecs: &[&str]| {
            let tracks: Vec<String> = codecs.iter().map(|c| c.to_string()).collect();
            text_subtitles(&tracks)
        };
        assert_eq!(subs(&[]), (vec![], true));
        assert_eq!(subs(&["ass", "subrip"]), (vec![0, 1], true));
        assert_eq!(
            subs(&["hdmv_pgs_subtitle", "subrip"]),
            (vec![1], false),
            "pictures stay behind"
        );
    }

    #[test]
    fn target_bitrate_scales_and_clamps() {
        assert_eq!(target_bitrate_kbps("light", 1280, 720), 400);
        assert_eq!(target_bitrate_kbps("balanced", 1280, 720), 750);
        assert_eq!(target_bitrate_kbps("quality", 1280, 720), 1350);
        // 480p (854x480) ~ 0.444x of 720p -> ~333 kbps
        let b480 = target_bitrate_kbps("balanced", 854, 480);
        assert!(b480 > 300 && b480 < 360);
        // Clamped at floor 150 and ceiling 4000
        assert_eq!(target_bitrate_kbps("light", 160, 120), 150);
        assert_eq!(target_bitrate_kbps("quality", 3840, 2160), 4000);
    }

    #[test]
    fn encoder_args_support_all_hardware_and_cpu_backends() {
        for (enc, expected) in [
            (Av1Encoder::Nvenc, "av1_nvenc"),
            (Av1Encoder::Amf, "av1_amf"),
            (Av1Encoder::Qsv, "av1_qsv"),
            (Av1Encoder::D3d12va, "av1_d3d12va"),
            (Av1Encoder::SvtAv1, "libsvtav1"),
            (Av1Encoder::Libaom, "libaom-av1"),
        ] {
            let args = encoder_args(enc, 750);
            assert!(args.windows(2).any(|w| w == ["-c:v", expected]));
            assert!(args.windows(2).any(|w| w == ["-b:v", "750k"]));
        }
    }
}
