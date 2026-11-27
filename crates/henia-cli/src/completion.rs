//! `completion`: the shell completion script of the `henia` command.

use std::io;

use crate::exit::Ended;

/// The shells a completion script is written for.
#[derive(Debug, Clone, Copy, clap::Subcommand)]
pub(crate) enum Shell {
    /// Generate the autocompletion script for bash
    Bash,
    /// Generate the autocompletion script for fish
    Fish,
    /// Generate the autocompletion script for powershell
    Powershell,
    /// Generate the autocompletion script for zsh
    Zsh,
}

/// Writes the completion script of `command` for `shell` to stdout.
pub(crate) fn run(shell: Shell, command: &mut clap::Command) -> Ended {
    let shell = match shell {
        Shell::Bash => clap_complete::Shell::Bash,
        Shell::Fish => clap_complete::Shell::Fish,
        Shell::Powershell => clap_complete::Shell::PowerShell,
        Shell::Zsh => clap_complete::Shell::Zsh,
    };
    let name = command.get_name().to_owned();
    clap_complete::generate(shell, command, name, &mut io::stdout());
    Ended::Done
}
