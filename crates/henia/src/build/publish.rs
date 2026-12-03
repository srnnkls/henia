//! Publishing harness builds below the build output: the output-safety
//! preflight, then writes in place or into a staging sibling swapped in
//! whole.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::{BuildError, HarnessBuild, OutputContent, OutputFile, OutputOrigin, Published};
use crate::artifact::Confinement;
use crate::config::{Clean, Config};
use crate::host::{Host, HostError};
use crate::library::{Library, Tier};
use crate::name::{FileMode, HarnessName};
use crate::profile::{HarnessConfig, ProfileLayers};

pub(super) fn publish(
    host: &impl Host,
    library: &Library,
    config: &Config,
    layers: &ProfileLayers,
    builds: &[HarnessBuild],
) -> Result<Published, BuildError> {
    let output = std::path::absolute(config.build().output().as_path())
        .map_err(|error| BuildError::Host(error.to_string()))?;
    let root = library
        .packages()
        .iter()
        .find(|package| package.tier() == Tier::Project)
        .map(|package| package.root().to_owned());
    let tables = config.harnesses().tables();
    let harnesses = builds
        .iter()
        .map(|build| {
            let harness = tables
                .get(build.harness())
                .map(|table| super::harness::harness_config(build.harness(), table, config, layers))
                .transpose()?;
            Ok((build.harness().clone(), harness))
        })
        .collect::<Result<BTreeMap<_, _>, BuildError>>()?;
    let protected = protected(library, root.as_deref(), harnesses.values().flatten());
    let clean = config.build().clean() == Clean::Replace;
    if clean {
        clean_output(host, &output, root.as_deref(), &protected)?;
    }
    preflight(host, &output, builds, &protected)?;
    let failures = builds
        .iter()
        .flat_map(|build| {
            build
                .failures
                .iter()
                .map(|(id, outcome)| (build.harness.clone(), id.clone(), outcome.clone()))
        })
        .collect::<Vec<_>>();
    let writer = Writer {
        host,
        library,
        root: root.as_deref(),
        harnesses: &harnesses,
    };
    let (written, write_errors) = match (clean, failures.is_empty()) {
        (true, false) => (BTreeMap::new(), Vec::new()),
        (true, true) => swap(host, &output, |stage| {
            let (written, errors) = writer.all(stage, builds);
            match errors.into_iter().next() {
                Some((_, error)) => Err(error),
                None => Ok((written, Vec::new())),
            }
        })?,
        (false, _) => writer.all(&output, builds),
    };
    Ok(Published {
        written,
        failures,
        write_errors,
    })
}

/// A canonical input no output may replace.
struct Protected {
    path: PathBuf,
    directory: bool,
}

/// The skill directories, command and agent files and project support
/// sources of the build.
fn protected<'a>(
    library: &Library,
    root: Option<&Path>,
    harnesses: impl Iterator<Item = &'a HarnessConfig>,
) -> Vec<Protected> {
    let skills = library
        .ordered()
        .map(|(_, _, skill)| skill)
        .chain(library.broken())
        .map(|skill| Protected {
            path: skill.dir().to_owned(),
            directory: true,
        });
    let documents =
        library
            .commands()
            .iter()
            .chain(library.agents())
            .map(|document| match document.main.path().parent() {
                Some(dir) if !document.files.is_empty() => Protected {
                    path: dir.to_owned(),
                    directory: true,
                },
                _ => Protected {
                    path: document.main.path().to_owned(),
                    directory: false,
                },
            });
    let support: Vec<Protected> = harnesses
        .flat_map(HarnessConfig::support_files)
        .filter_map(|file| {
            let source = file.source();
            Some(Protected {
                path: if source.is_absolute() {
                    source.to_owned()
                } else {
                    root?.join(source)
                },
                directory: false,
            })
        })
        .collect();
    skills.chain(documents).chain(support).collect()
}

/// Refuses a clean output that holds a canonical input or is not a real
/// directory.
fn clean_output(
    host: &impl Host,
    output: &Path,
    root: Option<&Path>,
    protected: &[Protected],
) -> Result<(), BuildError> {
    let destination = resolved(host, output)?;
    let inputs = root
        .into_iter()
        .chain(protected.iter().map(|input| input.path.as_path()));
    for input in inputs {
        if resolved(host, input)?.starts_with(&destination) {
            return Err(BuildError::CleanContainsSource {
                output: output.to_owned(),
                canonical: input.to_owned(),
            });
        }
    }
    let exists = host.canonicalize(output).is_ok();
    if host.is_link(output).map_err(|error| host_error(&error))?
        || exists && !host.is_dir(output).map_err(|error| host_error(&error))?
    {
        return Err(BuildError::CleanNotDirectory(output.to_owned()));
    }
    Ok(())
}

/// Refuses an output that collides, leaves its harness directory or
/// replaces a canonical input, symlinks followed.
fn preflight(
    host: &impl Host,
    output: &Path,
    builds: &[HarnessBuild],
    protected: &[Protected],
) -> Result<(), BuildError> {
    let real: Vec<(PathBuf, &Protected)> = protected
        .iter()
        .map(|input| Ok((resolved(host, &input.path)?, input)))
        .collect::<Result<_, BuildError>>()?;
    let mut destinations = BTreeSet::new();
    for build in builds {
        let boundary = output.join(build.harness.as_str());
        let real_boundary = resolved(host, &boundary)?;
        for path in build.files.keys() {
            let absolute = boundary.join(path.as_path());
            for input in protected {
                if absolute == input.path {
                    return Err(overwrite(&absolute, &input.path));
                }
                if input.directory && absolute.starts_with(&input.path) {
                    return Err(BuildError::InsideSkill {
                        output: absolute,
                        skill: input.path.clone(),
                    });
                }
            }
            let real_path = resolved(host, &absolute)?;
            if !destinations.insert(real_path.clone()) {
                return Err(BuildError::OutputCollision { path: real_path });
            }
            if !real_path.starts_with(&real_boundary) {
                return Err(BuildError::EscapesOutput {
                    output: absolute,
                    root: boundary,
                });
            }
            for (real_input, input) in &real {
                if real_path == *real_input || input.directory && real_path.starts_with(real_input)
                {
                    return Err(overwrite(&real_path, real_input));
                }
            }
        }
    }
    for path in &destinations {
        if let Some(parent) = path
            .ancestors()
            .skip(1)
            .find(|parent| destinations.contains(*parent))
        {
            return Err(BuildError::FileDirectoryCollision {
                file: parent.to_owned(),
                path: path.clone(),
            });
        }
    }
    Ok(())
}

fn overwrite(output: &Path, canonical: &Path) -> BuildError {
    BuildError::OverwritesSource {
        output: output.to_owned(),
        canonical: canonical.to_owned(),
    }
}

/// `path` with the symlinks of its longest existing ancestor resolved.
fn resolved(host: &impl Host, path: &Path) -> Result<PathBuf, BuildError> {
    for ancestor in path.ancestors() {
        match host.canonicalize(ancestor) {
            Ok(real) => {
                let rest = path.strip_prefix(ancestor).unwrap_or(path);
                return Ok(if rest.as_os_str().is_empty() {
                    real
                } else {
                    real.join(rest)
                });
            }
            Err(HostError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(host_error(&error)),
        }
    }
    Ok(path.to_owned())
}

/// Writes `write` into a staging sibling of `output`, then swaps it in for
/// `output`; a failure leaves `output` as it was.
fn swap<T>(
    host: &impl Host,
    output: &Path,
    write: impl FnOnce(&Path) -> Result<T, BuildError>,
) -> Result<T, BuildError> {
    let parent = output.parent().unwrap_or(output);
    let id = std::process::id();
    let stage = parent.join(format!(".henia-build-{id}"));
    let backup = parent.join(format!(".henia-previous-{id}"));
    host.remove(&stage)?;
    let swapped = write(&stage).and_then(|written| {
        replace(host, output, &stage, &backup)?;
        Ok(written)
    });
    host.remove(&stage)?;
    swapped
}

/// Replaces `output` with `stage` through `backup`, restoring `output` when
/// the stage cannot take its place.
fn replace(host: &impl Host, output: &Path, stage: &Path, backup: &Path) -> Result<(), BuildError> {
    if !host.is_dir(stage)? {
        return Ok(());
    }
    host.remove(backup)?;
    let had_output = host.is_dir(output)?;
    if had_output {
        host.rename(output, backup)?;
    }
    if let Err(error) = host.rename(stage, output) {
        if had_output {
            host.rename(backup, output)?;
        }
        return Err(error.into());
    }
    host.remove(backup)?;
    Ok(())
}

impl From<HostError> for BuildError {
    fn from(error: HostError) -> Self {
        host_error(&error)
    }
}

/// `error` with its causes, as a build error.
fn host_error(error: &HostError) -> BuildError {
    BuildError::Host(crate::problem::chained(error))
}

/// The files a publish failed to write, and why.
type WriteErrors = Vec<(PathBuf, BuildError)>;

/// Writes output files through a host.
struct Writer<'a, H> {
    host: &'a H,
    library: &'a Library,
    root: Option<&'a Path>,
    harnesses: &'a BTreeMap<HarnessName, Option<HarnessConfig>>,
}

impl<H: Host> Writer<'_, H> {
    /// Writes every build below `output`, a failed file not stopping the
    /// rest, and counts the artifacts each harness published.
    fn all(
        &self,
        output: &Path,
        builds: &[HarnessBuild],
    ) -> (BTreeMap<HarnessName, usize>, WriteErrors) {
        let mut written = BTreeMap::new();
        let mut errors = Vec::new();
        for build in builds {
            let dir = output.join(build.harness.as_str());
            let mut artifacts = 0;
            let mut config = false;
            for (path, file) in &build.files {
                let at = dir.join(path.as_path());
                if let Err(error) = self.file(build, &at, file) {
                    errors.push((at, error));
                    continue;
                }
                match file.origin {
                    OutputOrigin::Main(_) | OutputOrigin::Catalog => artifacts += 1,
                    OutputOrigin::Config(_) => config = true,
                    _ => {}
                }
            }
            written.insert(build.harness.clone(), artifacts + usize::from(config));
        }
        (written, errors)
    }

    fn file(&self, build: &HarnessBuild, at: &Path, file: &OutputFile) -> Result<(), BuildError> {
        let config = self.harnesses.get(&build.harness).and_then(Option::as_ref);
        let (bytes, mode) = materialize(
            self.host,
            self.root,
            file,
            config,
            self.library,
            &build.served,
        )?;
        self.host.write(at, &bytes)?;
        self.host.set_mode(at, mode)?;
        Ok(())
    }
}

/// Refuses `source` when its real path leaves `confined`.
fn confine(
    host: &impl Host,
    source: &Path,
    confined: Option<&Confinement>,
) -> Result<(), HostError> {
    let Some(confined) = confined else {
        return Ok(());
    };
    let real = host.canonicalize(source)?;
    let mut tree = host.canonicalize(&confined.manifest)?;
    for _ in 0..confined.depth {
        tree.pop();
    }
    let offer = host.canonicalize(&tree.join(&confined.offer))?;
    for bound in [tree, offer] {
        if !real.starts_with(&bound) {
            return Err(HostError::Io {
                path: source.to_owned(),
                source: std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!("links out of {}", bound.display()),
                ),
            });
        }
    }
    Ok(())
}

/// The bytes and mode of `file`: its bytes, a copy of its source, or its
/// support source below `root` expanded for `config` with the `served`
/// skills, else with its replacements alone.
///
/// # Errors
///
/// When a source cannot be read.
pub(crate) fn materialize(
    host: &impl Host,
    root: Option<&Path>,
    file: &OutputFile,
    config: Option<&HarnessConfig>,
    library: &Library,
    served: &BTreeSet<String>,
) -> Result<(Vec<u8>, FileMode), HostError> {
    Ok(match &file.content {
        OutputContent::Bytes(bytes) => (bytes.clone(), file.mode),
        OutputContent::Copy { source } => (host.read(source)?, host.mode(source)?),
        OutputContent::Support {
            source,
            replacements,
        } => {
            let source = match root {
                Some(root) if source.is_relative() => root.join(source),
                _ => source.clone(),
            };
            confine(host, &source, file.confined.as_ref())?;
            let bytes = host.read(&source)?;
            let bytes = match config {
                Some(config) => {
                    super::expand_served(&source, &bytes, replacements, config, library, served)
                }
                None => super::text::replace(&bytes, replacements),
            };
            (bytes, file.mode)
        }
    })
}
