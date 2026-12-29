use std::{
    borrow::Borrow,
    cell::RefCell,
    collections::HashMap,
    fmt::Write as _,
    hash::{Hash, Hasher},
    sync::{
        Arc, RwLock,
        atomic::{AtomicI64, AtomicU64, AtomicUsize, Ordering},
    },
    thread::LocalKey,
    time::Duration,
};

#[doc(hidden)]
pub const MAX_SERIES: usize = 512;
const OVERFLOW_LABEL: &str = "<overflow>";
const METRIC_SHARDS: usize = 16;
const MAX_HIST_BUCKETS: usize = 14;
const TLS_CACHE_SIZE: usize = 64;

#[doc(hidden)]
pub const HTTP_DURATION_BUCKETS: &[f64] = &[
    0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0,
];
pub(super) const AI_DURATION_BUCKETS: &[f64] =
    &[0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 20.0, 30.0, 60.0, 120.0];
pub(super) const JOB_DURATION_BUCKETS: &[f64] =
    &[0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0, 300.0];
pub(super) const PROBE_DURATION_BUCKETS: &[f64] =
    &[0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0];

static NEXT_METRIC_SHARD: AtomicUsize = AtomicUsize::new(0);
static NEXT_VEC_ID: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static METRIC_SHARD: usize =
        NEXT_METRIC_SHARD.fetch_add(1, Ordering::Relaxed) & (METRIC_SHARDS - 1);
    static COUNTER_CACHE: RefCell<Box<[Option<TlsCacheEntry<ShardedCounter>>]>> =
        RefCell::new(vec![None; TLS_CACHE_SIZE].into_boxed_slice());
    static HIST_CACHE: RefCell<Box<[Option<TlsCacheEntry<Histogram>>]>> =
        RefCell::new(vec![None; TLS_CACHE_SIZE].into_boxed_slice());
}

#[inline]
fn metric_shard() -> usize {
    METRIC_SHARD.with(|&s| s)
}

#[repr(align(64))]
#[derive(Default)]
pub(super) struct Padded<T>(pub(super) T);

pub(super) struct ShardedCounter {
    shards: Box<[Padded<AtomicU64>]>,
}

impl ShardedCounter {
    fn new() -> Self {
        let mut shards = Vec::with_capacity(METRIC_SHARDS);
        for _ in 0..METRIC_SHARDS {
            shards.push(Padded(AtomicU64::new(0)));
        }
        Self {
            shards: shards.into_boxed_slice(),
        }
    }

    #[inline]
    fn fetch_add(&self, delta: u64, order: Ordering) {
        self.shards[metric_shard()].0.fetch_add(delta, order);
    }

    fn load(&self, order: Ordering) -> u64 {
        self.shards.iter().map(|s| s.0.load(order)).sum()
    }
}

#[doc(hidden)]
pub struct ShardedGauge {
    pub(super) shards: Box<[Padded<AtomicI64>]>,
}

impl ShardedGauge {
    #[doc(hidden)]
    pub fn new() -> Self {
        let mut shards = Vec::with_capacity(METRIC_SHARDS);
        for _ in 0..METRIC_SHARDS {
            shards.push(Padded(AtomicI64::new(0)));
        }
        Self {
            shards: shards.into_boxed_slice(),
        }
    }

    #[inline]
    pub(super) fn fetch_add(&self, delta: i64, order: Ordering) {
        self.shards[metric_shard()].0.fetch_add(delta, order);
    }

    #[inline]
    pub(super) fn fetch_sub(&self, delta: i64, order: Ordering) {
        self.shards[metric_shard()].0.fetch_sub(delta, order);
    }

    #[doc(hidden)]
    pub fn fetch_add_at(&self, shard: usize, delta: i64, order: Ordering) {
        self.shards[shard].0.fetch_add(delta, order);
    }

    /// 跨分片加總；因不同執行緒分片非原子快照，極端競態下可能短暫出現負和，對外夾限在 >= 0。
    #[doc(hidden)]
    pub fn load(&self, order: Ordering) -> i64 {
        self.shards
            .iter()
            .map(|s| s.0.load(order))
            .sum::<i64>()
            .max(0)
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct LabelKey(Box<[Box<str>]>);

impl LabelKey {
    fn from_slices(labels: &[&str]) -> Self {
        Self(
            labels
                .iter()
                .map(|s| (*s).into())
                .collect::<Vec<Box<str>>>()
                .into_boxed_slice(),
        )
    }

    #[inline]
    fn matches(&self, labels: &[&str]) -> bool {
        self.0.len() == labels.len()
            && self
                .0
                .iter()
                .zip(labels.iter())
                .all(|(a, b)| a.as_ref() == *b)
    }
}

trait SliceKey {
    fn len(&self) -> usize;
    fn get(&self, idx: usize) -> &str;
}

impl SliceKey for LabelKey {
    #[inline]
    fn len(&self) -> usize {
        self.0.len()
    }

    #[inline]
    fn get(&self, idx: usize) -> &str {
        &self.0[idx]
    }
}

struct LookupKey<'a>(&'a [&'a str]);

impl SliceKey for LookupKey<'_> {
    #[inline]
    fn len(&self) -> usize {
        self.0.len()
    }

    #[inline]
    fn get(&self, idx: usize) -> &str {
        self.0[idx]
    }
}

impl<'a> Borrow<dyn SliceKey + 'a> for LabelKey {
    fn borrow(&self) -> &(dyn SliceKey + 'a) {
        self
    }
}

impl PartialEq for dyn SliceKey + '_ {
    fn eq(&self, other: &Self) -> bool {
        if self.len() != other.len() {
            return false;
        }
        for i in 0..self.len() {
            if self.get(i) != other.get(i) {
                return false;
            }
        }
        true
    }
}

impl Eq for dyn SliceKey + '_ {}

impl Hash for dyn SliceKey + '_ {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.len().hash(state);
        for i in 0..self.len() {
            self.get(i).hash(state);
        }
    }
}

impl Hash for LabelKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self as &dyn SliceKey).hash(state);
    }
}

#[inline]
fn cache_slot(vec_id: u64, labels: &[&str]) -> usize {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ vec_id.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    for s in labels {
        for &b in s.as_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h ^= 0xff;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    ((h ^ (h >> 32)) as usize) & (TLS_CACHE_SIZE - 1)
}

type TlsCache<V> = LocalKey<RefCell<Box<[Option<TlsCacheEntry<V>>]>>>;

struct TlsCacheEntry<V> {
    vec_id: u64,
    key: LabelKey,
    value: Arc<V>,
}

impl<V> Clone for TlsCacheEntry<V> {
    fn clone(&self) -> Self {
        Self {
            vec_id: self.vec_id,
            key: self.key.clone(),
            value: Arc::clone(&self.value),
        }
    }
}

fn overflow_key(len: usize) -> LabelKey {
    LabelKey(
        (0..len)
            .map(|_| Box::<str>::from(OVERFLOW_LABEL))
            .collect::<Vec<_>>()
            .into_boxed_slice(),
    )
}

fn bounded_key<V>(
    map: &HashMap<LabelKey, V>,
    key: LabelKey,
    label_count: usize,
) -> (LabelKey, bool) {
    let overflow = overflow_key(label_count);
    let has_overflow = map.contains_key(&overflow);
    let normal_cap = MAX_SERIES.saturating_sub(1);
    let normal_count = map.len() - usize::from(has_overflow);
    if normal_count >= normal_cap {
        (overflow, true)
    } else {
        (key, false)
    }
}

pub(super) fn read_lock<T>(lock: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(|e| e.into_inner())
}

fn write_lock<T>(lock: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    lock.write().unwrap_or_else(|e| e.into_inner())
}

pub(super) struct SeriesVec<V> {
    id: u64,
    label_names: &'static [&'static str],
    pub(super) series: RwLock<HashMap<LabelKey, Arc<V>>>,
}

impl<V> SeriesVec<V> {
    fn new(label_names: &'static [&'static str]) -> Self {
        Self {
            id: NEXT_VEC_ID.fetch_add(1, Ordering::Relaxed),
            label_names,
            series: RwLock::new(HashMap::new()),
        }
    }

    fn get_or_create(&self, labels: &[&str], make: impl FnOnce() -> V) -> Arc<V> {
        debug_assert_eq!(labels.len(), self.label_names.len());
        let lookup = LookupKey(labels);
        if let Some(entry) = read_lock(&self.series).get(&lookup as &dyn SliceKey) {
            return Arc::clone(entry);
        }
        let mut map = write_lock(&self.series);
        if let Some(entry) = map.get(&lookup as &dyn SliceKey) {
            return Arc::clone(entry);
        }
        let key = LabelKey::from_slices(labels);
        let (target_key, _) = bounded_key(&map, key, self.label_names.len());
        Arc::clone(map.entry(target_key).or_insert_with(|| Arc::new(make())))
    }

    #[inline]
    fn with_cached(
        &self,
        cache: &'static TlsCache<V>,
        labels: &[&str],
        make: impl FnOnce() -> V,
        op: impl FnOnce(&V),
    ) where
        V: 'static,
    {
        debug_assert_eq!(labels.len(), self.label_names.len());
        let slot = cache_slot(self.id, labels);
        let mut op = Some(op);
        let hit = cache.with(|tls| {
            if let Ok(guard) = tls.try_borrow()
                && let Some(entry) = &guard[slot]
                && entry.vec_id == self.id
                && entry.key.matches(labels)
            {
                if let Some(f) = op.take() {
                    f(&entry.value);
                }
                return true;
            }
            false
        });
        if hit {
            return;
        }
        if let Some(f) = op {
            self.with_cached_slow(cache, labels, slot, make, f);
        }
    }

    #[cold]
    fn with_cached_slow(
        &self,
        cache: &'static TlsCache<V>,
        labels: &[&str],
        slot: usize,
        make: impl FnOnce() -> V,
        op: impl FnOnce(&V),
    ) where
        V: 'static,
    {
        let lookup = LookupKey(labels);
        let existing = read_lock(&self.series)
            .get(&lookup as &dyn SliceKey)
            .cloned();
        if let Some(value) = existing {
            op(&value);
            let key = LabelKey::from_slices(labels);
            cache.with(|tls| {
                if let Ok(mut guard) = tls.try_borrow_mut() {
                    guard[slot] = Some(TlsCacheEntry {
                        vec_id: self.id,
                        key,
                        value,
                    });
                }
            });
            return;
        }
        let mut map = write_lock(&self.series);
        if let Some(value) = map.get(&lookup as &dyn SliceKey) {
            op(value);
            return;
        }
        let key = LabelKey::from_slices(labels);
        let (target_key, overflowed) = bounded_key(&map, key.clone(), self.label_names.len());
        let value = Arc::clone(map.entry(target_key).or_insert_with(|| Arc::new(make())));
        drop(map);
        op(&value);
        if !overflowed {
            cache.with(|tls| {
                if let Ok(mut guard) = tls.try_borrow_mut() {
                    guard[slot] = Some(TlsCacheEntry {
                        vec_id: self.id,
                        key,
                        value,
                    });
                }
            });
        }
    }

    fn render_each(
        &self,
        out: &mut String,
        name: &str,
        kind: &str,
        help: &str,
        mut write_entry: impl FnMut(&mut String, &[&str], &[Box<str>], &V),
    ) {
        let _ = writeln!(out, "# HELP {name} {help}");
        let _ = writeln!(out, "# TYPE {name} {kind}");
        let guard = read_lock(&self.series);
        let mut entries: Vec<(&LabelKey, &Arc<V>)> = guard.iter().collect();
        entries.sort_unstable_by(|a, b| a.0.cmp(b.0));
        for (values, entry) in entries {
            write_entry(out, self.label_names, &values.0, entry);
        }
    }
}

#[doc(hidden)]
pub struct CounterVec {
    pub(super) inner: SeriesVec<ShardedCounter>,
}

impl CounterVec {
    #[doc(hidden)]
    pub fn new(label_names: &'static [&'static str]) -> Self {
        Self {
            inner: SeriesVec::new(label_names),
        }
    }

    #[doc(hidden)]
    #[inline]
    pub fn inc(&self, labels: &[&str]) {
        self.inc_by(labels, 1);
    }

    pub(super) fn inc_by(&self, labels: &[&str], delta: u64) {
        if delta == 0 {
            return;
        }
        self.inner
            .with_cached(&COUNTER_CACHE, labels, ShardedCounter::new, |counter| {
                counter.fetch_add(delta, Ordering::Relaxed);
            });
    }

    #[doc(hidden)]
    pub fn series_len(&self) -> usize {
        read_lock(&self.inner.series).len()
    }

    #[doc(hidden)]
    pub fn render(&self, out: &mut String, name: &str, help: &str) {
        self.inner
            .render_each(out, name, "counter", help, |out, names, values, counter| {
                let v = counter.load(Ordering::Relaxed);
                write_metric_line(out, name, names, values, v);
            });
    }
}

pub(super) struct GaugeVec {
    inner: SeriesVec<AtomicI64>,
}

impl GaugeVec {
    pub(super) fn new(label_names: &'static [&'static str]) -> Self {
        Self {
            inner: SeriesVec::new(label_names),
        }
    }

    pub(super) fn get_or_create(&self, labels: &[&str]) -> Arc<AtomicI64> {
        self.inner.get_or_create(labels, || AtomicI64::new(0))
    }

    pub(super) fn render(&self, out: &mut String, name: &str, help: &str) {
        self.inner
            .render_each(out, name, "gauge", help, |out, names, values, gauge| {
                let v = gauge.load(Ordering::Relaxed);
                write_metric_line(out, name, names, values, v);
            });
    }
}

struct HistogramShard {
    buckets: [AtomicU64; MAX_HIST_BUCKETS],
    sum_micros: AtomicU64,
}

impl Default for HistogramShard {
    fn default() -> Self {
        Self {
            buckets: std::array::from_fn(|_| AtomicU64::new(0)),
            sum_micros: AtomicU64::new(0),
        }
    }
}

/// 單一數值直方圖（Histogram）；每個執行緒只寫入自己的快取行分片，匯出時再跨分片加總並轉為累計分桶。
/// `le="+Inf"` 與 `_count` 共用同一份桶位總和，確保並行寫入時仍嚴格滿足 Prometheus 直方圖不變量。
#[doc(hidden)]
pub struct Histogram {
    bounds: &'static [f64],
    shards: Box<[Padded<HistogramShard>]>,
}

impl Histogram {
    #[doc(hidden)]
    pub fn new(bounds: &'static [f64]) -> Self {
        assert!(
            bounds.len() < MAX_HIST_BUCKETS,
            "histogram bucket count {} exceeds MAX_HIST_BUCKETS {}",
            bounds.len(),
            MAX_HIST_BUCKETS
        );
        let mut shards = Vec::with_capacity(METRIC_SHARDS);
        for _ in 0..METRIC_SHARDS {
            shards.push(Padded(HistogramShard::default()));
        }
        Self {
            bounds,
            shards: shards.into_boxed_slice(),
        }
    }

    #[doc(hidden)]
    #[inline]
    pub fn observe(&self, duration: Duration) {
        let secs = duration.as_secs_f64();
        let idx = self
            .bounds
            .iter()
            .position(|&upper| secs <= upper)
            .unwrap_or(self.bounds.len());
        let shard = &self.shards[metric_shard()].0;
        shard.buckets[idx].fetch_add(1, Ordering::Relaxed);
        let micros = u64::try_from(duration.as_micros()).unwrap_or(u64::MAX);
        shard.sum_micros.fetch_add(micros, Ordering::Relaxed);
    }

    #[doc(hidden)]
    pub fn render<S: AsRef<str>>(
        &self,
        out: &mut String,
        name: &str,
        label_names: &[&str],
        values: &[S],
    ) {
        let mut cumulative: u64 = 0;
        for (idx, bound) in self.bounds.iter().enumerate() {
            let bucket_sum: u64 = self
                .shards
                .iter()
                .map(|s| s.0.buckets[idx].load(Ordering::Relaxed))
                .sum();
            cumulative += bucket_sum;
            write_histogram_bucket(
                out,
                name,
                label_names,
                values,
                &format_f64(*bound),
                cumulative,
            );
        }
        let inf_extra: u64 = self
            .shards
            .iter()
            .map(|s| s.0.buckets[self.bounds.len()].load(Ordering::Relaxed))
            .sum();
        let inf_total = cumulative + inf_extra;
        write_histogram_bucket(out, name, label_names, values, "+Inf", inf_total);
        let total_micros: u64 = self
            .shards
            .iter()
            .map(|s| s.0.sum_micros.load(Ordering::Relaxed))
            .sum();
        let sum_secs = total_micros as f64 / 1_000_000.0;
        write_metric_line(
            out,
            &format!("{name}_sum"),
            label_names,
            values,
            format_f64(sum_secs),
        );
        write_metric_line(
            out,
            &format!("{name}_count"),
            label_names,
            values,
            inf_total,
        );
    }
}

#[doc(hidden)]
pub struct HistogramVec {
    pub(super) inner: SeriesVec<Histogram>,
    bounds: &'static [f64],
}

impl HistogramVec {
    #[doc(hidden)]
    pub fn new(label_names: &'static [&'static str], bounds: &'static [f64]) -> Self {
        Self {
            inner: SeriesVec::new(label_names),
            bounds,
        }
    }

    #[doc(hidden)]
    pub fn observe(&self, labels: &[&str], duration: Duration) {
        let bounds = self.bounds;
        self.inner.with_cached(
            &HIST_CACHE,
            labels,
            || Histogram::new(bounds),
            |hist| {
                hist.observe(duration);
            },
        );
    }

    #[doc(hidden)]
    pub fn series_len(&self) -> usize {
        read_lock(&self.inner.series).len()
    }

    #[doc(hidden)]
    pub fn render(&self, out: &mut String, name: &str, help: &str) {
        self.inner
            .render_each(out, name, "histogram", help, |out, names, values, hist| {
                hist.render(out, name, names, values);
            });
    }
}

fn escape_label_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out
}

fn format_f64(value: f64) -> String {
    let s = format!("{value:.6}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub(super) fn write_scalar_gauge(out: &mut String, name: &str, help: &str, value: i64) {
    let _ = writeln!(out, "# HELP {name} {help}");
    let _ = writeln!(out, "# TYPE {name} gauge");
    let _ = writeln!(out, "{name} {value}");
}

pub(super) fn write_metric_line<S: AsRef<str>>(
    out: &mut String,
    name: &str,
    label_names: &[&str],
    values: &[S],
    value: impl std::fmt::Display,
) {
    let _ = write!(out, "{name}{{");
    for (i, (k, v)) in label_names.iter().zip(values.iter()).enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "{k}=\"{}\"", escape_label_value(v.as_ref()));
    }
    let _ = writeln!(out, "}} {value}");
}

fn write_histogram_bucket<S: AsRef<str>>(
    out: &mut String,
    name: &str,
    label_names: &[&str],
    values: &[S],
    le: &str,
    count: u64,
) {
    let _ = write!(out, "{name}_bucket{{");
    for (k, v) in label_names.iter().zip(values.iter()) {
        let _ = write!(out, "{k}=\"{}\",", escape_label_value(v.as_ref()));
    }
    let _ = writeln!(out, "le=\"{le}\"}} {count}");
}
