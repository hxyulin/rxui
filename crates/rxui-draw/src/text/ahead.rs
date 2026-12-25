//! Glyphs generated together for the texts being prepared, on several threads when there
//! are enough of them.
//!
//! Preparation looks glyphs up, places them in the atlas and reports errors one by one, in
//! the order of the texts. Only the generation of their images moves ahead of it. Without
//! errors, the number of threads changes neither the atlas nor the picture.
use super::*;
use rustc_hash::FxHashSet;

/// Glyphs of a layout searched for missing images at a time. It bounds the work for a long
/// text with a single new glyph.
const WINDOW: usize = 4096;
/// Estimated bytes of images generated at a time. Texts that need more generate the rest
/// when they get there.
const MAX_BYTES: usize = 16 * 1024 * 1024;

/// Coverage images below which the calling thread generates all.
const MIN_THREADED_WORK: usize = 24;
const WORK_PER_THREAD: usize = 8;
/// More threads gain little and cost more CPU time.
const MAX_THREADS: usize = 6;
/// One field takes longer than starting all threads.
const FIELD_WORK: usize = MIN_THREADED_WORK;

/// A missing glyph.
struct Job<'a> {
    font: &'a TextFont,
    key: Key,
    /// The image that is needed instead if `key` turns out to be a raster fallback.
    fallback: Option<Key>,
}
#[derive(Default)]
struct Jobs<'a> {
    list: Vec<Job<'a>>,
    seen: FxHashSet<Key>,
    /// Images to generate, with a field counting as [`FIELD_WORK`].
    work: usize,
    bytes: usize,
}
impl<'a> Jobs<'a> {
    fn add(&mut self, key: Key, fallback: Option<Key>, font: &'a TextFont) {
        if self.seen.insert(key) {
            self.list.push(Job {
                font,
                key,
                fallback,
            });
            self.count(key);
        }
    }
    fn count(&mut self, key: Key) {
        let (work, bytes) = match key.representation {
            Representation::Coverage { size, .. } => (1, f32::from_bits(size).powi(2) as usize),
            Representation::Mtsdf { pixels_per_em, .. } => {
                (FIELD_WORK, 4 * pixels_per_em.pow(2) as usize)
            }
        };
        self.work += work;
        self.bytes += bytes;
    }
    fn full(&self) -> bool {
        self.bytes >= MAX_BYTES
    }
}

pub(super) struct Ahead {
    /// One for each thread, starting with the calling one.
    pub(super) generators: Vec<GlyphGenerator>,
    page_size: u32,
    glyphs: FxHashMap<Key, Result<CpuGlyph, TextRenderError>>,
    /// Whether a caller further up ends the batch.
    batch: bool,
    pub(super) max_threads: usize,
    /// Whether a missing glyph ends the preparation.
    pub(super) cached_only: bool,
}
impl Ahead {
    pub(super) fn new(page_size: u32) -> Self {
        Self {
            generators: vec![GlyphGenerator::new(page_size)],
            page_size,
            glyphs: FxHashMap::default(),
            batch: false,
            max_threads: MAX_THREADS,
            cached_only: false,
        }
    }
    /// Drops generated glyphs and the font caches of the generators.
    pub(super) fn clear(&mut self) {
        self.generators = vec![GlyphGenerator::new(self.page_size)];
        self.glyphs.clear();
    }
    pub(super) fn keep(&mut self, key: Key, glyph: CpuGlyph) {
        self.glyphs.insert(key, Ok(glyph));
    }
    fn generate(&mut self, jobs: &Jobs<'_>) {
        self.run(jobs);
        // Glyphs at several positions share a fallback.
        let mut fallbacks = Jobs::default();
        for job in &jobs.list {
            if let Some(key) = job.fallback
                && matches!(
                    self.glyphs.get(&job.key),
                    Some(Ok(CpuGlyph::RasterFallback))
                )
            {
                fallbacks.add(key, None, job.font);
            }
        }
        if !fallbacks.list.is_empty() {
            self.run(&fallbacks);
        }
    }
    fn run(&mut self, jobs: &Jobs<'_>) {
        let threads = threads(jobs.work, jobs.list.len()).min(self.max_threads);
        while self.generators.len() < threads {
            self.generators.push(GlyphGenerator::new(self.page_size));
        }
        let next = AtomicUsize::new(0);
        let work = |generator: &mut GlyphGenerator| {
            let mut done = Vec::new();
            while let Some(job) = jobs.list.get(next.fetch_add(1, Ordering::Relaxed)) {
                done.push((job.key, generator.generate(job.key, job.font)));
            }
            done
        };
        // In a browser, results with a wgpu error cannot leave their thread.
        #[cfg(not(target_arch = "wasm32"))]
        if threads > 1 {
            let (own, others) = self.generators[..threads].split_first_mut().unwrap();
            std::thread::scope(|scope| {
                // Without a thread, the others do its part.
                let handles: Vec<_> = others
                    .iter_mut()
                    .filter_map(|generator| {
                        std::thread::Builder::new()
                            .name("rxui-glyphs".into())
                            .spawn_scoped(scope, crate::priority::inherit(|| work(generator)))
                            .ok()
                    })
                    .collect();
                self.glyphs.extend(work(own));
                for handle in handles {
                    match handle.join() {
                        Ok(done) => self.glyphs.extend(done),
                        Err(panic) => std::panic::resume_unwind(panic),
                    }
                }
            });
            return;
        }
        self.glyphs.extend(work(&mut self.generators[0]));
    }
}
/// Starting and joining a thread costs 20 to 30 microseconds, and an image 4 to 12. Threads
/// kept waiting would save about 30 microseconds of a frame, too little to keep them.
fn threads(work: usize, jobs: usize) -> usize {
    static AVAILABLE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    if cfg!(target_arch = "wasm32") || work < MIN_THREADED_WORK {
        return 1;
    }
    let available =
        *AVAILABLE.get_or_init(|| std::thread::available_parallelism().map_or(1, usize::from));
    (work / WORK_PER_THREAD)
        .min(MAX_THREADS)
        .min(available)
        .min(jobs)
        .max(1)
}

impl TextRenderer {
    /// Runs `prepare` and writes the glyphs it placed in the atlas in one go.
    pub(super) fn batch<R>(&mut self, prepare: impl FnOnce(&mut Self) -> R) -> R {
        // Also when `prepare` panics: texts it prepared before can still be drawn.
        struct Batch<'a>(&'a mut TextRenderer, bool);
        impl Drop for Batch<'_> {
            fn drop(&mut self) {
                self.0.ahead.batch = self.1;
                if !self.1 {
                    self.0.write_pending(|_| true);
                    self.0.ahead.glyphs.clear();
                }
            }
        }
        let outer = std::mem::replace(&mut self.ahead.batch, true);
        prepare(Batch(self, outer).0)
    }
    /// Generates the glyphs that `texts` lack together, on several threads if that pays,
    /// and then runs `prepare`, which prepares these texts one by one.
    ///
    /// Without errors, the results are those of [`Self::prepare_text`] alone. It returns when
    /// everything is generated and uploaded. Submit draws of these texts only after this
    /// returns. Texts missing from `texts` can be prepared too. They generate their own
    /// glyphs. Invalid texts are left for `prepare` to report.
    pub fn prepare_together<R>(
        &mut self,
        texts: &[(Arc<TextLayout>, TextPreparation)],
        prepare: impl FnOnce(&mut Self) -> R,
    ) -> R {
        profiling::scope!("rxui_draw::prepare_together");
        self.batch(|text| {
            let mut jobs = Jobs::default();
            for (layout, preparation) in texts {
                if validate_preparation(*preparation).is_ok()
                    && text.sizes_fit(layout, *preparation)
                {
                    text.find_missing(layout, *preparation, 0..layout.glyphs().len(), &mut jobs);
                }
            }
            text.ahead.generate(&jobs);
            prepare(text)
        })
    }
    /// Prepares a text if no glyph has to be generated for it, and returns `None` otherwise.
    /// Pass the others to [`Self::prepare_together`]. For RXUI's painter.
    #[doc(hidden)]
    pub fn prepare_cached_text(
        &mut self,
        layout: &TextLayout,
        preparation: impl Into<TextPreparation>,
    ) -> Result<Option<PreparedText>, TextRenderError> {
        let hits = self.stats.cache_hits;
        self.ahead.cached_only = true;
        let result = self.prepare_text(layout, preparation);
        self.ahead.cached_only = false;
        match result {
            Err(TextRenderError::PreparationIncomplete) => {
                self.stats.cache_hits = hits;
                Ok(None)
            }
            result => result.map(Some),
        }
    }
    /// The image of a glyph that is not cached.
    pub(super) fn generated(
        &mut self,
        key: Key,
        at: GlyphAt<'_>,
    ) -> Result<CpuGlyph, TextRenderError> {
        if let Some(glyph) = self.ahead.glyphs.remove(&key) {
            return glyph;
        }
        let glyphs = at.layout.glyphs();
        let window = at.index..glyphs.len().min(at.index + WINDOW);
        let mut jobs = Jobs::default();
        jobs.add(key, None, &at.layout.fonts()[glyphs[at.index].font_index]);
        self.find_missing(at.layout, at.preparation, window, &mut jobs);
        self.ahead.generate(&jobs);
        self.ahead.glyphs.remove(&key).unwrap()
    }
    /// Adds the glyphs in `range` that are neither cached nor generated to `jobs`.
    fn find_missing<'a>(
        &self,
        layout: &'a TextLayout,
        preparation: TextPreparation,
        range: Range<usize>,
        jobs: &mut Jobs<'a>,
    ) {
        let scale = preparation.raster_scale();
        let max = self.options.max_raster_size;
        for glyph in &layout.glyphs()[range] {
            if jobs.full() {
                return;
            }
            let font = &layout.fonts()[glyph.font_index];
            let physical_size = glyph.font_size * scale;
            // An invalid position fails in the preparation itself.
            let Ok((key, coverage, _)) =
                glyph_keys(glyph, font, preparation, raster_size(physical_size, max))
            else {
                continue;
            };
            let fallback = Some(Key {
                representation: coverage,
                ..key
            })
            .filter(|fallback| *fallback != key && physical_size <= max);
            // Whether the fallback is needed, if that is known already.
            let needed = match (self.cache.get(&key), self.ahead.glyphs.get(&key)) {
                (Some(cached), _) => matches!(cached.source, GlyphSource::RasterFallback),
                (None, Some(glyph)) => matches!(glyph, Ok(CpuGlyph::RasterFallback)),
                (None, None) => {
                    let fallback = fallback.filter(|key| !self.cache.contains_key(key));
                    jobs.add(key, fallback, font);
                    continue;
                }
            };
            if let Some(fallback) = fallback
                && needed
                && !self.cache.contains_key(&fallback)
                && !self.ahead.glyphs.contains_key(&fallback)
            {
                jobs.add(fallback, None, font);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn few_glyphs_stay_on_the_calling_thread() {
        assert_eq!(threads(0, 0), 1);
        assert_eq!(threads(MIN_THREADED_WORK - 1, 23), 1);
        assert_eq!(threads(FIELD_WORK, 1), 1, "one field cannot be split");
        for (work, jobs) in [(24, 24), (24, 12), (2 * FIELD_WORK, 2), (10_000, 5_000)] {
            let threads = threads(work, jobs);
            assert!((1..=MAX_THREADS.min(jobs)).contains(&threads));
        }
        let available = std::thread::available_parallelism().map_or(1, usize::from);
        assert_eq!(threads(10_000, 5_000), MAX_THREADS.min(available));
    }
}
