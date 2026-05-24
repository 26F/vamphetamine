use ffmpeg_next as ffmpeg;
use ffmpeg_next::software::scaling::{context::Context, flag::Flags};
use ffmpeg_next::format::Pixel;
use sdl2::event::Event;
use sdl2::pixels::Color;
use sdl2::keyboard::Keycode;
use sdl2::image::LoadTexture;
use sdl2::rect::Rect;
use sdl2::mouse::MouseButton;
use std::process::Command;
use rand::prelude::*;
use std::time::Duration;
use std::fs::File;
use std::io::{Write, BufWriter, Read, BufReader};
use std::env;
use std::io::Cursor;

const V_THUMB_W: u32 = 156;
const V_THUMB_H: u32 = 86;
const NCHANS: u32 = 3;
const NTHUMBNS: u32 = 64;
const DSP_WIDTH:  u32 = 1280;
const DSP_HEIGHT: u32 = 720;
const WINDOW_SIZE_W: u32 = 1024;
const WINDOW_SIZE_H: u32 = 576;

struct VData {
    frame_rate: f64,
    num_frames: u64,
    page_byte_lengths: Vec<u32>,
    pages: Vec<Vec<u8>>,
}

fn random_fn() -> String {
	let mut rng = rand::rng();
	rng.random_range(0..1000000000).to_string() + &".mp4"
}

struct SelectionRect
{
    page_id: usize,
    rect: Rect,
    row: usize,
    col: usize,
}

fn cut_video_segment(
    input_path: &str, 
    output_path: &str, 
    start_sec: f64, 
    end_sec: f64
) -> Result<(), Box<dyn std::error::Error>> {
    
    let start_str = format!("{:.6}", start_sec);
    let duration_str = format!("{:.6}", end_sec - start_sec);

    println!("Executing precise FFmpeg re-encoded cut: {} -> {}", start_str, output_path);

    let output = Command::new("ffmpeg")
        .arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
        // 1. Keep -ss BEFORE -i so it seeks instantly to the rough spot
        .arg("-ss")
        .arg(&start_str)
        .arg("-i")
        .arg(input_path)
        .arg("-t")
        .arg(&duration_str)
        // 2. RE-ENCODE the video (using standard H.264 video codec)
        .arg("-c:v")
        .arg("libx264")
        // 3. Keep a balanced quality profile (23 is standard default, lower is higher quality)
        .arg("-crf")
        .arg("23")
        // 4. Use a fast preset so it doesn't take all day to process
        .arg("-preset")
        .arg("veryfast")
        // 5. Copy the audio without re-encoding it (saves CPU time and maintains original quality)
        .arg("-c:a")
        .arg("copy")
        .arg("-y")
        .arg(output_path)
        .output()?;

    if !output.status.success() {
        let err_msg = String::from_utf8_lossy(&output.stderr);
        return Err(format!("FFmpeg failed: {}", err_msg).into());
    }

    Ok(())
}

fn calculate_cut(n_fs: f64, n_fe: f64, fps: f64) -> (f64, f64) {
    (n_fs / fps, n_fe / fps)
}

fn ffplay_video_cut(video_path: &str, st: f64, et: f64) -> std::io::Result<()> {
    let duration = et - st;
    let start_arg = format!("{:.6}", st);
    let duration_arg = format!("{:.6}", duration);
    println!("-ss {} -t {}", start_arg, duration_arg);
    Command::new("ffplay")
        .arg(video_path)
        .arg("-ss")
        .arg(&start_arg)
        .arg("-t")
        .arg(&duration_arg)
        .arg("-autoexit")
        .spawn()?;
    Ok(())
}

fn get_frame_number(c_idx: usize, grid_x: usize, grid_y: usize) -> usize {
    let page_offset = c_idx * NTHUMBNS as usize;
    let current_page_slot = (grid_y * 8) + grid_x;
    page_offset + current_page_slot
}

fn draw_thick_rect(
    canvas: &mut sdl2::render::Canvas<sdl2::video::Window>, 
    rect: sdl2::rect::Rect, 
    thickness: i32
) -> Result<(), String> {
    for i in 0..thickness {
        // Inset the rectangle boundaries by 'i' pixels on all sides
        let thick_rect = sdl2::rect::Rect::new(
            rect.x() + i,
            rect.y() + i,
            // Guard against shrinking below 1 pixel
            (rect.width() as i32 - (i * 2)).max(1) as u32,
            (rect.height() as i32 - (i * 2)).max(1) as u32,
        );
        canvas.draw_rect(thick_rect)?;
    }
    Ok(())
}

fn grid_rect_pos(mx: f32, my: f32) -> (i32, i32, i32, i32) {
    // 1. Define your padding values exactly matching how you draw them
    let padding_x = 4.0; // Change this to your actual horizontal padding
    let padding_y = 4.0; // Change this to your actual vertical padding

    // 2. The true size of one grid step is the thumbnail size PLUS the gap
    let step_w = V_THUMB_W as f32 + padding_x;
    let step_h = V_THUMB_H as f32 + padding_y;

    // 3. Calculate the column and row index based on the full step sizes
    let col_index = (mx / step_w).floor() as i32;
    let row_index = (my / step_h).floor() as i32;

    // 4. Bound check using your grid counts
    let cols_count = (DSP_WIDTH as f32 / step_w).floor() as i32;
    let rows_count = (DSP_HEIGHT as f32 / step_h).floor() as i32;
    
    let col_index = col_index.clamp(0, cols_count - 1);
    let row_index = row_index.clamp(0, rows_count - 1);

    // 5. Snap back using the exact same step math so the rect aligns with the image
    let snapped_x = col_index * step_w as i32;
    let snapped_y = row_index * step_h as i32;

    (snapped_x, snapped_y, col_index, row_index)
}

fn create_file_name(s: &str) -> String {
    let mut r: String = String::new();
    for c in s.chars() {
        if c == '.' {
            break;
        }
        if c.is_alphanumeric() || c == '-' || c == '_' {
            r.push(c);    
        }
        
    }
    r + &".vdata".to_owned()
}

fn sdl2_video_editor(vdata: VData, filen: &str) -> Result<(), Box<dyn std::error::Error>> {
    println!("Initializing SDL2...");

    let sdl_ctx = sdl2::init().map_err(|e| e.to_string())?;
    let video_subsystem = sdl_ctx.video().map_err(|e| e.to_string())?;

    let sdl2_window = video_subsystem
        .window("vamphetamine", WINDOW_SIZE_W, WINDOW_SIZE_H)
        .position_centered()
        .build()
        .map_err(|e| e.to_string())?;

    let mut canvas = sdl2_window.into_canvas().build().map_err(|e| e.to_string())?;
    
    canvas.set_logical_size(DSP_WIDTH, DSP_HEIGHT).map_err(|e| e.to_string())?;

    let texture_creator = canvas.texture_creator();

    if vdata.pages.is_empty() {
        return Err("vdata contains no thumbnails!".into());
    }
    
    let mut c_page_idx: usize = 0;
    // 

    //let mut active_texture = &vdata.pages[0];
    let mut active_texture = texture_creator.load_texture_bytes(&vdata.pages[c_page_idx])
    .map_err(|e| format!("Failed to load JPEG bytes into SDL2 texture: {}", e))?;

    let mut event_pump = sdl_ctx.event_pump().map_err(|e| e.to_string())?;
    let mut live_x = 0;
    let mut live_y = 0;
    let mut start_selection_rect: Option<SelectionRect> = None;
    let mut end_selection_rect:   Option<SelectionRect> = None;
    let mut rng = rand::rng();
    'running: loop {
        // let mouse_state = event_pump.mouse_state();
        // let live_x = mouse_state.x();
        // let live_y = mouse_state.y();
            // drawing selection rectangles
        let mut page_changed = false;
        for event in event_pump.poll_iter() {
            match event {
                Event::Quit{..} => break 'running,
                Event::KeyDown{keycode: Some(Keycode::Escape), .. } => {
                    start_selection_rect = None;
                    end_selection_rect   = None;
                }
                Event::KeyDown{keycode: Some(Keycode::D), .. } => {
                    if c_page_idx + 1 >= vdata.pages.len() {
                        c_page_idx = 0;
                        page_changed = true;
                    } else {
                        c_page_idx += 1;
                        page_changed = true;
                    }
                }
                Event::KeyDown{keycode: Some(Keycode::R), ..} => {
                    c_page_idx = rng.random_range(0..vdata.pages.len()) as usize;
                    page_changed = true; 
                }
                Event::KeyDown{keycode: Some(Keycode::C), repeat: false, ..} => {
    				if let (Some(s), Some(e)) = (&start_selection_rect, &end_selection_rect) {
    					let s_num_frames = get_frame_number(s.page_id, s.col, s.row);
                        let e_num_frames = get_frame_number(e.page_id, e.col, e.row);
                        let fps = vdata.frame_rate;
                        let (start_t, end_t) = calculate_cut(s_num_frames as f64, e_num_frames as f64, fps);
                    	let _ = cut_video_segment(filen, &random_fn(), start_t, end_t);    
    				}
                	
                }
                Event::KeyDown{keycode: Some(Keycode::Return), repeat: false, .. } => {
                    if let (Some(s), Some(e)) = (&start_selection_rect, &end_selection_rect) {
                        let s_num_frames = get_frame_number(s.page_id, s.col, s.row);
                        let e_num_frames = get_frame_number(e.page_id, e.col, e.row);
                        let fps = vdata.frame_rate;
                        let (start_t, end_t) = calculate_cut(s_num_frames as f64, e_num_frames as f64, fps);
                        let _ = ffplay_video_cut(filen, start_t, end_t);
                    }                   
                }
                Event::MouseMotion{x, y, .. } => {
                    live_x = x;
                    live_y = y;
                }
                Event::MouseButtonDown{mouse_btn, .. } => {
                    if mouse_btn == MouseButton::Left {
                        let (r_x, r_y, col, row) = grid_rect_pos(live_x as f32, live_y as f32);
                        if let Some(ref end_pos) = end_selection_rect {
                            if get_frame_number(c_page_idx, col as usize, row as usize) <= get_frame_number(end_pos.page_id, end_pos.col, end_pos.row) {
                                start_selection_rect = Some(SelectionRect{page_id: c_page_idx, rect: Rect::new(r_x, r_y, V_THUMB_W, V_THUMB_H), row: row as usize, col: col as usize});        
                            } 
                        } else {
                            start_selection_rect = Some(SelectionRect{page_id: c_page_idx, rect: Rect::new(r_x, r_y, V_THUMB_W, V_THUMB_H), row: row as usize, col: col as usize});
                        }
                        
                    } else if mouse_btn == MouseButton::Right {
                        let (r_x, r_y, col, row) = grid_rect_pos(live_x as f32, live_y as f32);
                        if let Some(ref spos) = start_selection_rect {
                            if get_frame_number(c_page_idx, col as usize, row as usize) >= get_frame_number(spos.page_id, spos.col, spos.row) {
                                end_selection_rect = Some(SelectionRect{page_id: c_page_idx, rect: Rect::new(r_x, r_y, V_THUMB_W, V_THUMB_H), row: row as usize, col: col as usize});        
                            }
                        } else {
                            end_selection_rect = Some(SelectionRect{page_id: c_page_idx, rect: Rect::new(r_x, r_y, V_THUMB_W, V_THUMB_H), row: row as usize, col: col as usize});
                        }
                        
                    }
                }
                Event::MouseWheel{y, .. } => {
                    if y > 0 {
                            if c_page_idx + 1 >= vdata.pages.len() {
                            c_page_idx = 0;
                            page_changed = true;
                        } else {
                            c_page_idx += 1;
                            page_changed = true;
                        }
                    } else if y < 0 {
                            if c_page_idx == 0 {
                            c_page_idx = vdata.pages.len() - 1;
                            page_changed = true;
                        } else {
                            c_page_idx -= 1;
                            page_changed = true;
                        }
                    }
                }
                Event::KeyDown{keycode: Some(Keycode::A), ..} => {
                    if c_page_idx == 0 {
                        c_page_idx = vdata.pages.len() - 1;
                        page_changed = true;
                    } else {
                        c_page_idx -= 1;
                        page_changed = true;
                    }
                }
                _ => {}
            }
        }

        if page_changed {
            active_texture = texture_creator.load_texture_bytes(&vdata.pages[c_page_idx])
            .map_err(|e| format!("Failed to swap texture: {}", e))?;
        }

        canvas.set_draw_color(Color::RGB(0, 0, 0));
        canvas.clear();

        canvas.copy(&active_texture, None, None).map_err(|e| e.to_string())?;

        if let Some(ref rct) = start_selection_rect {
            if rct.page_id == c_page_idx {
                canvas.set_draw_color(Color::BLUE);
                draw_thick_rect(&mut canvas, rct.rect, 4).map_err(|e| e.to_string())?;    
            }
        }
        
        if let Some(ref rct) = end_selection_rect {
            if rct.page_id == c_page_idx {
                canvas.set_draw_color(Color::RED);
                draw_thick_rect(&mut canvas, rct.rect, 4).map_err(|e| e.to_string())?;    
            }
        }

        if let (Some(s), Some(e)) = (&start_selection_rect, &end_selection_rect) {
            if get_frame_number(s.page_id, s.row, s.col) == get_frame_number(e.page_id, e.row, e.col) {
                canvas.set_draw_color(Color::RGB(128, 0, 128));
                draw_thick_rect(&mut canvas, s.rect, 4).map_err(|e| e.to_string())?;
            }
        }

        canvas.present();

        std::thread::sleep(Duration::new(0, 1_000_000_000u32 / 60));
    }
    Ok(())
}

fn load_vdata(filename: &str) -> Result<VData, Box<dyn std::error::Error>> {
    let file = File::open(filename)?;
    let mut reader = BufReader::new(file);

    let mut f64_buf = [0u8; 8];
    let mut u64_buf = [0u8; 8];

    reader.read_exact(&mut f64_buf)?;
    let frame_rate = f64::from_le_bytes(f64_buf);

    reader.read_exact(&mut u64_buf)?;
    let num_frames = u64::from_le_bytes(u64_buf);

    reader.read_exact(&mut u64_buf)?;
    let total_pages = u64::from_le_bytes(u64_buf);

    let mut page_byte_lengths = Vec::with_capacity(total_pages as usize);
    let mut u32_buf = [0u8; 4];
    for _ in 0..total_pages {
        reader.read_exact(&mut u32_buf)?;
        page_byte_lengths.push(u32::from_le_bytes(u32_buf));
    }

    let mut pages = Vec::with_capacity(total_pages as usize);
    for &length in &page_byte_lengths {
        let mut jpeg_buffer = vec![0u8; length as usize];
        reader.read_exact(&mut jpeg_buffer)?;
        pages.push(jpeg_buffer);
    }

    Ok(VData{
        frame_rate, 
        num_frames,
        page_byte_lengths,
        pages,
    })
}

fn dump_data(vdata: VData, fns: String) -> Result<(), Box<dyn std::error::Error>> {
    let output_file = File::create(create_file_name(&fns))?;
    let mut writer  = BufWriter::new(output_file);
    writer.write_all(&vdata.frame_rate.to_le_bytes())?;
    writer.write_all(&vdata.num_frames.to_le_bytes())?;
    let total_pages = vdata.pages.len() as u64;
    writer.write_all(&total_pages.to_le_bytes())?;

    for page_length in &vdata.page_byte_lengths {
        writer.write_all(&page_length.to_le_bytes())?;
    }

    for page in &vdata.pages {
        writer.write_all(page)?;
    }
    writer.flush()?;
    println!("{} pages stored in vdata", total_pages);
    Ok(())
}

fn stitch_page(b_frame: &mut Vec<u8>, thumbs: &Vec<Vec<u8>>) {
    // Layout Constants
    const THUMB_W: usize = 156;
    const THUMB_H: usize = 86;
    const CELL_W: usize = 160;  // 156 width + 4 padding
    const CELL_H: usize = 90;   // 86 height + 4 padding
    const CANVAS_W: usize = 1280;
    const NCHANS: usize = 3;

    // Loop through every thumbnail we have (up to 64)
    for (idx, thumb) in thumbs.iter().enumerate() {
        // 1. Figure out which row and column this thumbnail belongs to (0 to 7)
        let col = idx % 8;
        let row = idx / 8;

        // 2. Calculate the starting pixel coordinates on our big 1280x720 canvas.
        // We add an extra +2 pixel offset to perfectly center our 156x86 thumb 
        // inside its 160x90 grid cell space!
        let start_x = (col * CELL_W) + 2;
        let start_y = (row * CELL_H) + 2;

        // 3. Copy the thumbnail into the canvas row-by-row
        for t_row in 0..THUMB_H {
            // Find where this specific horizontal line of pixels starts in the thumbnail
            let thumb_start = t_row * THUMB_W * NCHANS;
            let thumb_end = thumb_start + (THUMB_W * NCHANS);

            // Find exactly where that same line of pixels needs to land on the 720p canvas
            let canvas_y = start_y + t_row;
            let canvas_start = ((canvas_y * CANVAS_W) + start_x) * NCHANS;
            let canvas_end = canvas_start + (THUMB_W * NCHANS);

            // Blast the line of pixels across natively!
            b_frame[canvas_start..canvas_end].copy_from_slice(&thumb[thumb_start..thumb_end]);
        }
    }
}

fn write_jpeg_frame(vdata: &mut VData, current_page_thumbs: &mut Vec<Vec<u8>>) {
    let mut b_frame: Vec<u8> = vec![0; DSP_WIDTH as usize * DSP_HEIGHT as usize * NCHANS as usize];
    stitch_page(&mut b_frame, &current_page_thumbs);
    let mut jpeg_bytes: Vec<u8> = Vec::new();
    
    {
        let mut cursor = Cursor::new(&mut jpeg_bytes);
        image::write_buffer_with_format(
            &mut cursor,
            &b_frame,
            DSP_WIDTH as u32,
            DSP_HEIGHT as u32,
            image::ExtendedColorType::Rgb8,
            image::ImageFormat::Jpeg
        ).expect("Failed to compress JPEG image frame");
    }

    let num_bytes = jpeg_bytes.len();
    vdata.pages.push(jpeg_bytes);
    vdata.page_byte_lengths.push(num_bytes as u32);
    current_page_thumbs.clear();
}

fn build_data_dump(video_path: &str) -> Result<(), Box<dyn std::error::Error>> {
    ffmpeg::init()?;

    println!("Opening video file: {}", video_path);
    let mut input = ffmpeg::format::input(&video_path)?;

    let video_stream = input
        .streams()
        .best(ffmpeg::media::Type::Video)
        .ok_or("Could not find video stream in this file")?;

    let video_stream_index = video_stream.index();

    let avg_fps = video_stream.avg_frame_rate();
    let frame_rate = avg_fps.numerator() as f64 / avg_fps.denominator() as f64;
    let num_frames = video_stream.frames() as u64;

    let mut vdata = VData{frame_rate, num_frames, page_byte_lengths: Vec::new(), pages: Vec::new()};

    let decoder_context = ffmpeg::codec::context::Context::from_parameters(video_stream.parameters())?;
    let mut decoder = decoder_context.decoder().video()?;

    let mut scaler = Context::get(
        decoder.format(),
        decoder.width(),
        decoder.height(),
        Pixel::RGB24,
        V_THUMB_W,
        V_THUMB_H,
        Flags::BILINEAR,
    )?;

    let mut scaled_frame = ffmpeg::util::frame::Video::empty();

    let mut current_page_thumbs: Vec<Vec<u8>> = Vec::with_capacity(64);

    println!("Decoder initialized. Extracting frames...");

    for (stream, packet) in input.packets() {
        if stream.index() == video_stream_index {
            decoder.send_packet(&packet)?;
            let mut decoded_frame = ffmpeg::util::frame::Video::empty();

            while decoder.receive_frame(&mut decoded_frame).is_ok() {

                scaler.run(&decoded_frame, &mut scaled_frame)?;

                let mut thumb_bytes = vec![0u8; V_THUMB_W as usize * V_THUMB_H as usize * NCHANS as usize];
                let data = scaled_frame.data(0);
                let stride = scaled_frame.stride(0);

                for row in 0..86 {
                    let start = row * stride;
                    let end = start + (156 * 3);
                    let dest_start = row * (156 * 3);
                    thumb_bytes[dest_start..dest_start + (156 * 3)].copy_from_slice(&data[start..end]);
                }
                
                current_page_thumbs.push(thumb_bytes);
                
                if current_page_thumbs.len() == NTHUMBNS as usize {
                    // stitch thumbnails into one frame 
                    // and then push to vdata.pages
                    write_jpeg_frame(&mut vdata, &mut current_page_thumbs);
                }
            }
        }
    }

    if !current_page_thumbs.is_empty() {
        write_jpeg_frame(&mut vdata, &mut current_page_thumbs);
    }

    let _ = dump_data(vdata, video_path.to_string());
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().collect();

    let video_idx = args.iter().position(|arg| arg == "-i");
    let video_path = match video_idx {
        Some(idx) if idx + 1 < args.len() => &args[idx + 1],
        _ => {
            println!("Usage: vamphetamine -i mymovie.mp4");
            return Ok(());
        }
    };

    if let Ok(vdata) = load_vdata(&create_file_name(video_path)) {
        let _ = sdl2_video_editor(vdata, video_path);
    } else {
        let _ = build_data_dump(video_path);
        if let Ok(vdata) = load_vdata(&create_file_name(video_path)) {
            let _ = sdl2_video_editor(vdata, video_path);
        }
    }

    Ok(())
}
