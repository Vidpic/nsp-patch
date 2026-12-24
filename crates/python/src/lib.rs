//! The native half of the Python package `nsp_patch`. The package in
//! `crates/python/python/nsp_patch` holds the public API.
//!
//! The tests are in `crates/python/tests` and run with pytest. `cargo test`
//! does not run them.

use nsp_patch::{Changes, Error, Format, Info, Keys, Profile};
use pyo3::create_exception;
use pyo3::exceptions::{PyOSError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyBytes;
use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

create_exception!(
    nsp_patch,
    PatchError,
    PyValueError,
    "A file that is damaged or does not fit, a missing key, or changes that cannot be made."
);

type Files = BTreeMap<String, Vec<u8>>;
/// version, game, update name, meta version, program id, build id
type InfoFields = (String, String, String, u32, String, String);

fn failure(error: Error) -> PyErr {
    let text = error.to_string();
    match error {
        // with a number, Python picks the subclass, such as FileNotFoundError
        Error::File(path, e) => match e.raw_os_error() {
            Some(n) => PyOSError::new_err((n, reason(&e), path.into_os_string())),
            None => PyOSError::new_err(text),
        },
        Error::Read(e) | Error::Write(e) => match e.raw_os_error() {
            Some(n) => PyOSError::new_err((n, reason(&e))),
            None => PyOSError::new_err(text),
        },
        _ => PatchError::new_err(text),
    }
}

/// The message without "(os error 2)", as Python adds the number itself.
fn reason(e: &io::Error) -> String {
    let text = e.to_string();
    text.split(" (os error").next().unwrap_or(&text).to_owned()
}

fn format(magic: [u8; 8]) -> Format {
    Format {
        magic,
        extension: "",
    }
}

fn fields(i: Info) -> InfoFields {
    (
        i.version,
        i.game,
        i.update_name,
        i.meta_version,
        i.program_id,
        i.build_id,
    )
}

#[pymodule(name = "_nsp_patch")]
mod native {
    use super::*;

    #[pymodule_export]
    use super::PatchError;

    #[pyfunction]
    fn create_profile(
        py: Python<'_>,
        base: PathBuf,
        update: PathBuf,
        keys: PathBuf,
        out: PathBuf,
    ) -> PyResult<()> {
        py.detach(|| Profile::new(&base, &update, &Keys::load(&keys)?)?.save(&out))
            .map_err(failure)
    }

    #[pyfunction]
    fn verify(py: Python<'_>, base: PathBuf, update: PathBuf, keys: PathBuf) -> PyResult<usize> {
        let counts = py.detach(|| nsp_patch::verify(&base, &update, &Keys::load(&keys)?));
        Ok(counts.map_err(failure)?.files)
    }

    #[pyfunction]
    #[allow(clippy::too_many_arguments)]
    fn create(
        py: Python<'_>,
        out: PathBuf,
        magic: [u8; 8],
        profile: PathBuf,
        version: String,
        game: String,
        update_name: String,
        meta_version: u32,
        code: Vec<(u32, Vec<u8>)>,
        romfs: Files,
        control: Files,
        legal: Files,
        manual: Files,
    ) -> PyResult<InfoFields> {
        let changes = Changes {
            version,
            game,
            update_name,
            meta_version,
            code,
            romfs,
            control,
            legal,
            manual,
        };
        py.detach(|| format(magic).create(&Profile::load(&profile)?, &changes, &out))
            .map(fields)
            .map_err(failure)
    }

    #[pyfunction]
    fn read_info(patch: PathBuf, magic: [u8; 8]) -> PyResult<InfoFields> {
        format(magic)
            .open(&patch)
            .map(|p| fields(p.info))
            .map_err(failure)
    }

    #[pyfunction]
    fn nacp_to_json(data: &[u8]) -> PyResult<String> {
        nsp_patch::nacp::to_json(data).map_err(failure)
    }

    #[pyfunction]
    fn nacp_from_json(py: Python<'_>, text: &str, version: &str) -> PyResult<Py<PyBytes>> {
        let data = nsp_patch::nacp::from_json(text, version).map_err(failure)?;
        Ok(PyBytes::new(py, &data).unbind())
    }

    #[pyfunction]
    fn check(
        py: Python<'_>,
        patch: PathBuf,
        magic: [u8; 8],
        update: PathBuf,
        keys: PathBuf,
    ) -> PyResult<()> {
        py.detach(|| {
            format(magic)
                .open(&patch)?
                .check(&update, &Keys::load(&keys)?)
        })
        .map_err(failure)
    }

    #[pyfunction]
    fn apply(
        py: Python<'_>,
        patch: PathBuf,
        magic: [u8; 8],
        update: PathBuf,
        keys: PathBuf,
        out: PathBuf,
        progress: Option<Py<PyAny>>,
    ) -> PyResult<()> {
        let mut raised = None;
        let result = py.detach(|| {
            let patch = format(magic).open(&patch)?;
            patch.apply(&update, &Keys::load(&keys)?, &out, &mut |done, total| {
                Python::attach(|py| {
                    // lets Ctrl+C stop the work
                    py.check_signals()?;
                    progress
                        .as_ref()
                        .map(|f| f.call1(py, (done, total)))
                        .transpose()
                })
                .map(|_| ())
                .map_err(|e| {
                    raised = Some(e);
                    Error::Cancelled
                })
            })
        });
        match raised {
            Some(e) => Err(e),
            None => result.map_err(failure),
        }
    }
}
