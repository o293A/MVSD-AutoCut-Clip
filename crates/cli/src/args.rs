//! Command line arguments.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};
use mvsd_autocut_core::params::{AspectFormat, Encoder, OutputMode};
use mvsd_autocut_core::preset::{DEFAULT_PRESET, Preset};

#[derive(Parser)]
#[command(
    name = "mvsd-autocut-cli",
    version,
    about = "Detects kills in MVSD clips and builds the montage"
)]
pub struct Cli {
    /// Folder or executable of ffmpeg
    #[arg(long, global = true)]
    pub ffmpeg: Option<PathBuf>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// Detects the kills of every clip of a folder
    Analyze {
        #[command(flatten)]
        input: Input,
    },
    /// Shows the segments and videos that an export would produce
    Plan {
        #[command(flatten)]
        input: Input,
        #[command(flatten)]
        cut: Overrides,
    },
    /// Writes the videos
    Export {
        #[command(flatten)]
        input: Input,
        #[command(flatten)]
        cut: Overrides,
        #[command(flatten)]
        export: ExportArgs,
    },
    /// Writes a contact sheet with one thumbnail per kill
    Preview {
        #[command(flatten)]
        input: Input,
        /// JPEG file to write
        #[arg(short, long)]
        output: PathBuf,
        /// Replace an existing file without asking
        #[arg(long)]
        overwrite: bool,
    },
}

#[derive(Args)]
pub struct Input {
    pub folder: PathBuf,
    /// Machine readable output
    #[arg(long)]
    pub json: bool,
    /// Built-in or saved preset
    #[arg(long, default_value = DEFAULT_PRESET)]
    pub preset: String,
    /// Clips analysed at once (0: automatic)
    #[arg(long, default_value_t = 0)]
    pub threads: u32,
    /// Decode in software
    #[arg(long)]
    pub no_hwaccel: bool,
    #[arg(long, conflicts_with = "cache_dir")]
    pub no_cache: bool,
    #[arg(long)]
    pub cache_dir: Option<PathBuf>,
}

/// Values replacing those of the preset.
#[derive(Args)]
pub struct Overrides {
    /// Seconds kept before the first kill of a segment
    #[arg(long, allow_negative_numbers = true)]
    pre: Option<f64>,
    /// Seconds kept after the last kill
    #[arg(long, allow_negative_numbers = true)]
    post: Option<f64>,
    /// Largest gap between two kills of a segment
    #[arg(long)]
    gap: Option<f64>,
    #[arg(long)]
    mode: Option<Mode>,
    /// Target duration of a video, in seconds
    #[arg(long)]
    target: Option<f64>,
}

#[derive(Args)]
pub struct ExportArgs {
    /// Folder receiving the videos
    #[arg(short, long)]
    pub output: PathBuf,
    /// 9:16 with a blurred background
    #[arg(long)]
    vertical: bool,
    /// Drop the game sound
    #[arg(long)]
    mute: bool,
    #[arg(long)]
    encoder: Option<EncoderChoice>,
    /// Videos encoded at once (0: automatic)
    #[arg(long, default_value_t = 0)]
    pub jobs: u32,
    /// Replace existing files without asking
    #[arg(long)]
    pub overwrite: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum Mode {
    Split,
    Best,
    All,
}

#[derive(Clone, Copy, ValueEnum)]
enum EncoderChoice {
    Auto,
    Nvenc,
    Qsv,
    Amf,
    X264,
}

impl Overrides {
    pub fn apply(&self, preset: &mut Preset) {
        let (cut, output) = (&mut preset.cut, &mut preset.output);
        cut.pre_roll = self.pre.unwrap_or(cut.pre_roll);
        cut.post_roll = self.post.unwrap_or(cut.post_roll);
        cut.max_gap = self.gap.unwrap_or(cut.max_gap);
        output.target_duration = self.target.unwrap_or(output.target_duration);
        if let Some(mode) = self.mode {
            output.mode = match mode {
                Mode::Split => OutputMode::Split,
                Mode::Best => OutputMode::Best,
                Mode::All => OutputMode::All,
            };
        }
    }
}

impl ExportArgs {
    pub fn apply(&self, preset: &mut Preset) {
        let output = &mut preset.output;
        if self.vertical {
            output.format = AspectFormat::Vertical;
        }
        output.mute |= self.mute;
        if let Some(choice) = self.encoder {
            output.encoder = match choice {
                EncoderChoice::Auto => Encoder::Auto,
                EncoderChoice::Nvenc => Encoder::Nvenc,
                EncoderChoice::Qsv => Encoder::Qsv,
                EncoderChoice::Amf => Encoder::Amf,
                EncoderChoice::X264 => Encoder::X264,
            };
        }
    }
}
