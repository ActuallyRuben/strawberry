use std::ffi::{c_uint, c_ushort};
use std::time::Duration;
use ez_ffmpeg::{FfmpegContext, FfmpegScheduler, Input, Output};
use snafu::{OptionExt, ResultExt};
use crate::libdrc::{drc_delete_streamer, drc_flipping_mode_DRC_NO_FLIP, drc_pixel_format_DRC_BGRA, drc_shutdown_pad};

mod libdrc;

const WIDTH: usize = 864;
const HEIGHT: usize = 480;

#[derive(Copy, Clone)]
struct SendCell<T>(T);

unsafe impl<T> Send for SendCell<T> {}

fn main() -> Result<(), snafu::Whatever> {
    let streamer = unsafe {
        let streamer = libdrc::drc_new_streamer();
        let result = libdrc::drc_start_streamer(streamer);
        assert_eq!(result, 1);
        SendCell(streamer)
    };
    let mut input = Input::new("/home/ruben/rick.mkv").set_readrate(1.0);

    let vid_out = Output::new_by_write_callback({
        let mut buffer = Vec::new();
        move |bytes| {
            let streamer = streamer;
            const BYTES_EXPECTED: usize = WIDTH * HEIGHT * 4;

            buffer.extend(bytes);
            if buffer.len() >= BYTES_EXPECTED {
                let frame = std::mem::replace(&mut buffer, Vec::new());
                unsafe {
                    libdrc::drc_push_vid_frame(streamer.0, frame.as_ptr(), frame.len() as c_uint, WIDTH as c_ushort, HEIGHT as c_ushort, drc_pixel_format_DRC_BGRA, drc_flipping_mode_DRC_NO_FLIP);
                }
            }
            bytes.len() as i32
        }
    })
        .set_format("rawvideo")
        .set_pix_fmt("bgra")
        .disable_audio();

    let audio_out = Output::new_by_write_callback(move |bytes| {
        unsafe {
            let streamer = streamer;
            libdrc::drc_push_aud_frame(streamer.0, bytes.as_ptr().cast(), bytes.len() as u32 / 2);
        }
        bytes.len() as i32
    })
        .set_format("s16le")
        .set_audio_codec("pcm_s16le")
        .set_audio_sample_rate(48000)
        .disable_video();

    let scheduler = FfmpegContext::builder()
        .input(input)
        .outputs(vec![vid_out, audio_out])
        .build().unwrap().start().unwrap();
    scheduler.wait().unwrap();

    unsafe {
        drc_delete_streamer(streamer.0);
    }
    Ok(())
}
