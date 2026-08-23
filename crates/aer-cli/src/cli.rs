use std::path::PathBuf;

use clap::Args;
use clap::Parser;
use clap::Subcommand;

#[derive(Debug, Parser)]
#[command(name = "aer")]
#[command(version)]
#[command(about = "Transparent command launcher with Codex-derived policy and sandboxing")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    Exec(ExecArgs),
    File(FileArgs),
}

#[derive(Debug, Args)]
pub struct ExecArgs {
    #[arg(long, value_name = "PATH")]
    pub cwd: PathBuf,

    #[arg(long, value_name = "DIR")]
    pub rules: PathBuf,

    #[arg(long = "profile-file", value_name = "PATH")]
    pub profile_file: Option<PathBuf>,

    #[arg(long, value_name = "NAME")]
    pub profile: String,

    #[arg(long = "env", value_name = "KEY=VALUE")]
    pub env: Vec<String>,

    #[arg(long)]
    pub clear_env: bool,

    #[arg(long)]
    pub pty: bool,

    #[arg(
        value_name = "COMMAND",
        required = true,
        trailing_var_arg = true,
        allow_hyphen_values = true
    )]
    pub command: Vec<String>,
}

#[derive(Debug, Args)]
pub struct FileArgs {
    #[arg(long, value_name = "PATH")]
    pub cwd: PathBuf,

    #[arg(long = "profile-file", value_name = "PATH")]
    pub profile_file: Option<PathBuf>,

    #[arg(long, value_name = "NAME")]
    pub profile: String,

    #[command(subcommand)]
    pub command: FileCommand,
}

#[derive(Debug, Subcommand)]
pub enum FileCommand {
    Read {
        path: PathBuf,
    },
    Write {
        path: PathBuf,
        #[arg(long)]
        content: String,
    },
    List {
        path: PathBuf,
    },
    Mkdir {
        path: PathBuf,
        #[arg(long)]
        parents: bool,
    },
    Remove {
        path: PathBuf,
        #[arg(long)]
        recursive: bool,
    },
    Move {
        source: PathBuf,
        destination: PathBuf,
    },
    Stat {
        path: PathBuf,
    },
}
