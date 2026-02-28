use ez_ffmpeg::{FfmpegContext, FfmpegScheduler, Input, Output};
use snafu::OptionExt;
use snafu::{Report, ResultExt};
use std::process::Termination;
use strawberry::Streamer;
use strawberry::cmd::data::UvcUacPayload;
use strawberry::cmd::{CommandHandler, generic};
use strawberry::frame::Frame;
use strawberry_x264::{Colorspace, Image, Plane};
use tokio::time::{Duration, Instant};

const WIDTH: usize = 864;
const HEIGHT: usize = 480;

struct MyFrame(Vec<u8>);

impl Frame for MyFrame {
    fn as_image(&self) -> Image<'_> {
        let (y_plane, uv) = self.0.split_at(WIDTH * HEIGHT);
        let (u_plane, v_plane) = uv.split_at(WIDTH * HEIGHT / 4);
        Image::new(
            Colorspace::I420,
            WIDTH as i32,
            HEIGHT as i32,
            &[
                Plane {
                    data: y_plane,
                    stride: WIDTH as i32,
                },
                Plane {
                    data: u_plane,
                    stride: WIDTH as i32 / 2,
                },
                Plane {
                    data: v_plane,
                    stride: WIDTH as i32 / 2,
                },
            ],
        )
    }
}

#[snafu::report]
async fn uvc_handler(cmd_handler: CommandHandler) -> Result<(), snafu::Whatever> {
    let mut state = UvcUacPayload::default();
    let result: Result<(), snafu::Whatever> = (async {
        loop {
            let resp = cmd_handler
                .command(&state)
                .await
                .whatever_context("send uvc uac")?;

            state.mic_volume = resp.mic_volume.get().into();
            state.mic_jack_volume = resp.mic_jack_volume.get().into();
            state.mic_enable = resp.mic_enabled;
            state.cam_power_freq = resp.cam_power_freq;
            state.cam_auto_expo = resp.cam_auto_expo;
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    })
    .await;
    Report::from(result).report();
    Ok(())
}

async fn launch_uvc() -> Result<(), snafu::Whatever> {
    let cmd_handler = CommandHandler::new()
        .await
        .whatever_context("command handler")?;
    let resp = cmd_handler
        .command(&generic::GetUicFirmware)
        .await
        .whatever_context("get uic firmware")?;
    eprintln!("{resp:?}");
    tokio::spawn(async move { uvc_handler(cmd_handler).await.report() });
    Ok(())
}

#[snafu::report]
#[tokio::main]
async fn main() -> Result<(), snafu::Whatever> {
    launch_uvc().await?;

    let streamer = Streamer::<MyFrame>::new()
        .await
        .whatever_context("gamepad streamer")?;

    let video = std::env::args().nth(1).expect("file passed as argument");

    let vid_out = Output::new_by_write_callback({
        let mut buffer = Vec::new();
        let streamer = streamer.clone();
        move |bytes| {
            const BYTES_EXPECTED: usize = WIDTH * HEIGHT * 3 / 2;

            buffer.extend(bytes);
            if buffer.len() >= BYTES_EXPECTED {
                let frame = std::mem::replace(&mut buffer, Vec::new());
                streamer
                    .push_frame(MyFrame(frame))
                    .expect("uh oh spaghetti o's");
            }
            bytes.len() as i32
        }
    })
    .set_format("rawvideo")
    .set_pix_fmt("yuv420p")
    .disable_audio();

    let audio_out = Output::new_by_write_callback(move |bytes| {
        streamer.push_audio(bytes.into_iter().copied());
        bytes.len() as i32
    })
    .set_format("s16le")
    .set_audio_codec("pcm_s16le")
    .set_audio_sample_rate(48000)
    .disable_video();

    let context = FfmpegContext::builder()
        .input(Input::new(video).set_readrate(1.0))
        .outputs(vec![vid_out, audio_out])
        .build()
        .whatever_context("ffmpeg build")?;

    FfmpegScheduler::new(context)
        .start()
        .whatever_context("ffmpeg start")?
        .await
        .whatever_context("ffmpeg wait")?;

    Ok(())
}
