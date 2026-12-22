//! PDF pages for the reader through Windows' own renderer (`Windows.Data.Pdf`), so no PDF engine ships with Granary.
//! One worker thread owns the open document; pages come back as PNG bytes at the width asked for.
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};

type Reply = tokio::sync::oneshot::Sender<Result<Rendered, String>>;

pub struct Rendered {
    pub png: Vec<u8>,
    pub pages: u32,
    pub page: u32,
}

struct Job {
    bytes: Arc<Vec<u8>>,
    page: Option<u32>,
    start: f64,
    width: u32,
    reply: Reply,
}

fn worker() -> &'static Mutex<Sender<Job>> {
    static TX: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        let spawned = std::thread::Builder::new().name("pdf".into()).spawn(move || {
            #[cfg(windows)]
            // SAFETY: initialises COM for this thread only, once, before any WinRT call on it.
            let _ = unsafe {
                windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED)
            };
            let mut open: Option<(Arc<Vec<u8>>, imp::Doc)> = None;
            loop {
                let mut job = match rx.recv_timeout(std::time::Duration::from_secs(30)) {
                    Ok(job) => job,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        open = None;
                        continue;
                    }
                    Err(_) => break,
                };
                // Only the newest page is shown: a held arrow key must not render every page it passes.
                while let Ok(newer) = rx.try_recv() {
                    job = newer;
                }
                if job.reply.is_closed() {
                    continue;
                }
                let same = open.as_ref().is_some_and(|(b, _)| Arc::ptr_eq(b, &job.bytes));
                if !same {
                    open = imp::load(&job.bytes).ok().map(|d| (job.bytes.clone(), d));
                }
                let result = match &open {
                    Some((_, doc)) => imp::render(doc, job.page, job.start, job.width),
                    None => Err("the PDF could not be opened".into()),
                };
                let _ = job.reply.send(result);
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(%e, "pdf worker did not start");
        }
        Mutex::new(tx)
    })
}

/// Render page `page` (0-based) of a PDF at `width` pixels; also says how many pages it has.
pub async fn render(bytes: Arc<Vec<u8>>, page: Option<u32>, start: f64, width: u32) -> Result<Rendered, String> {
    let (reply, rx) = tokio::sync::oneshot::channel();
    let job = Job {
        bytes,
        page,
        start,
        width: width.clamp(200, 4000),
        reply,
    };
    worker()
        .lock()
        .map_err(|_| "pdf worker".to_owned())?
        .send(job)
        .map_err(|_| "pdf worker stopped".to_owned())?;
    rx.await.map_err(|_| "pdf worker stopped".to_owned())?
}

#[cfg(windows)]
mod imp {
    use super::Rendered;
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};

    pub type Doc = PdfDocument;

    fn err(e: windows::core::Error) -> String {
        e.message().to_string()
    }

    pub fn load(bytes: &[u8]) -> Result<Doc, String> {
        let mem = InMemoryRandomAccessStream::new().map_err(err)?;
        let w = DataWriter::CreateDataWriter(&mem).map_err(err)?;
        w.WriteBytes(bytes).map_err(err)?;
        w.StoreAsync().map_err(err)?.join().map_err(err)?;
        w.DetachStream().map_err(err)?;
        mem.Seek(0).map_err(err)?;
        PdfDocument::LoadFromStreamAsync(&mem).map_err(err)?.join().map_err(err)
    }

    pub fn render(doc: &Doc, page: Option<u32>, start: f64, width: u32) -> Result<Rendered, String> {
        let pages = doc.PageCount().map_err(err)?;
        let page = page
            .unwrap_or_else(|| crate::reader::page_for(start, pages as usize) as u32)
            .min(pages.saturating_sub(1));
        let p = doc.GetPage(page).map_err(err)?;
        let opts = PdfPageRenderOptions::new().map_err(err)?;
        opts.SetDestinationWidth(width).map_err(err)?;
        let out = InMemoryRandomAccessStream::new().map_err(err)?;
        p.RenderWithOptionsToStreamAsync(&out, &opts)
            .map_err(err)?
            .join()
            .map_err(err)?;
        let size = u32::try_from(out.Size().map_err(err)?).map_err(|_| "page too large".to_owned())?;
        out.Seek(0).map_err(err)?;
        let r = DataReader::CreateDataReader(&out).map_err(err)?;
        r.LoadAsync(size).map_err(err)?.join().map_err(err)?;
        let mut png = vec![0u8; size as usize];
        r.ReadBytes(&mut png).map_err(err)?;
        Ok(Rendered { png, pages, page })
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Rendered;
    pub struct Doc;
    pub fn load(_: &[u8]) -> Result<Doc, String> {
        Err("PDF needs Windows".into())
    }
    pub fn render(_: &Doc, _: Option<u32>, _: f64, _: u32) -> Result<Rendered, String> {
        Err("PDF needs Windows".into())
    }
}
