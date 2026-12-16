//! Optional FCI timing. No file/console I/O or blocking locks in the callback.
use franka_rust::{FrankaEmika, types::robot_state::RobotStateInter};
use robot_behavior::RobotResult;
use std::{
    fs::File,
    io::{self, BufWriter, Write},
    sync::{Arc, RwLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const KEEP: usize = 8192;

#[derive(Clone, Copy, Default)]
struct Sample {
    elapsed: Duration,
    gap: Duration,
    period: Duration,
    work: Duration,
    rate: Option<f64>,
    fresh: Option<bool>,
    nonzero: bool,
}

#[derive(Default)]
struct Stats {
    n: u64,
    last: Duration,
    longest_gap: Duration,
    longest_work: Duration,
    longest_period: Duration,
    thresholds: [u64; 4],
    skipped: u64,
    stale: u64,
    nonzero: u64,
    valid: u64,
    min_rate: Option<f64>,
    sum_rate: f64,
}

impl Stats {
    fn add(&mut self, s: Sample) {
        if self.n > 0 {
            for (count, ms) in self.thresholds.iter_mut().zip([2, 5, 10, 20]) {
                *count += u64::from(s.gap >= Duration::from_millis(ms));
            }
            self.skipped += (s.period.as_millis() as u64).saturating_sub(1);
            self.longest_period = self.longest_period.max(s.period);
            self.longest_gap = self.longest_gap.max(s.gap);
            // Keep the initial zero in CSV but exclude it from success statistics.
            if let Some(rate) = s.rate.filter(|r| (0.0..=1.0).contains(r)) {
                self.min_rate = Some(self.min_rate.unwrap_or(1.0).min(rate));
                self.sum_rate += rate;
                self.valid += 1;
            }
        }
        self.longest_work = self.longest_work.max(s.work);
        self.stale += u64::from(s.fresh == Some(false));
        self.nonzero += u64::from(s.nonzero);
        self.last = s.elapsed;
        self.n += 1;
    }
}

pub(crate) struct Trace {
    state: Arc<RwLock<RobotStateInter>>,
    start: Instant,
    first: Option<Instant>,
    stats: Stats,
    rows: Vec<Sample>,
}

impl Trace {
    pub(crate) fn new(robot: &FrankaEmika) -> Self {
        let rows = vec![Sample::default(); KEEP];
        Self {
            state: robot.robot_impl.robot_state.clone(),
            start: Instant::now(),
            first: None,
            stats: Stats::default(),
            rows,
        }
    }

    pub(crate) fn record(&mut self, entered: Instant, period: Duration, fresh: Option<bool>, v: [f64; 6]) {
        let work = entered.elapsed();
        let elapsed = entered.duration_since(*self.first.get_or_insert(entered));
        // franka_rust publishes the newest state before invoking this callback.
        // Never wait for another reader/writer or perform another network read.
        let rate = self.state.try_read().ok().map(|s| s.control_command_success_rate);
        let row = Sample {
            elapsed,
            gap: elapsed.saturating_sub(self.stats.last),
            period,
            work,
            rate,
            fresh,
            nonzero: v != [0.0; 6],
        };
        self.rows[self.stats.n as usize % KEEP] = row;
        self.stats.add(row);
    }

    pub(crate) fn report(&self, name: &str, result: &RobotResult<()>) {
        let s = &self.stats;
        let hz = (s.n > 1 && !s.last.is_zero()).then(|| (s.n - 1) as f64 / s.last.as_secs_f64());
        let avg = (s.valid > 0).then(|| s.sum_rate / s.valid as f64);
        let summary = format!(
            "mode={name} outcome={result:?} callbacks={} first_after={:?} span={:?} hz={hz:?}\n\
             max_gap={:?} max_callback_body={:?} max_robot_period={:?} skipped_state_ids={} gaps_ge_2_5_10_20_ms={:?}\n\
             success_samples={} min_success={:?} mean_success={avg:?} stale_pad_cycles={} nonzero_cycles={}",
            s.n, self.first.map(|t| t.duration_since(self.start)), s.last, s.longest_gap,
            s.longest_work, s.longest_period, s.skipped, s.thresholds, s.valid, s.min_rate, s.stale, s.nonzero,
        );
        println!("{summary}");
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
        let base = format!("fci-{name}-{stamp}-{}", std::process::id());
        if let Err(e) = self.save(&base, &summary) {
            eprintln!("Unable to save FCI timing: {e}");
        } else {
            println!("FCI timing: {base}.log and {base}.csv");
        }
    }

    fn save(&self, base: &str, summary: &str) -> io::Result<()> {
        writeln!(File::create_new(format!("{base}.log"))?, "{summary}")?;
        let out = BufWriter::new(File::create_new(format!("{base}.csv"))?);
        self.csv(out)
    }

    fn csv(&self, mut out: impl Write) -> io::Result<()> {
        writeln!(out, "cycle,elapsed_us,local_gap_us,robot_period_us,callback_ns,success_rate,pad_fresh,nonzero_command")?;
        let n = self.stats.n;
        for i in n.saturating_sub(KEEP as u64)..n {
            let r = self.rows[i as usize % KEEP];
            writeln!(out, "{},{},{},{},{},{},{},{}", i + 1, r.elapsed.as_micros(), r.gap.as_micros(),
                r.period.as_micros(), r.work.as_nanos(),
                r.rate.map(|v| v.to_string()).unwrap_or_default(),
                r.fresh.map(|v| v.to_string()).unwrap_or_default(), r.nonzero)?;
        }
        out.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separates_local_and_robot_time_and_ignores_startup_rate() {
        let mut stats = Stats::default();
        stats.add(Sample { rate: Some(0.0), ..Default::default() });
        for (ms, rate) in [(2, Some(0.98)), (5, None), (10, Some(0.9)), (20, Some(1.0))] {
            stats.add(Sample { gap: Duration::from_millis(ms), period: Duration::from_millis(3),
                rate, ..Default::default() });
        }
        assert_eq!(stats.thresholds, [4, 3, 2, 1]);
        assert_eq!(stats.skipped, 8);
        assert_eq!(stats.min_rate, Some(0.9));
        assert_eq!(stats.valid, 3);
    }

    #[test]
    fn retains_last_cycles_in_order() {
        let mut t = Trace { state: Arc::new(RwLock::new(RobotStateInter::default())),
            start: Instant::now(), first: None, stats: Stats::default(), rows: vec![Sample::default(); KEEP] };
        for _ in 0..KEEP + 3 {
            t.record(Instant::now(), Duration::from_millis(1), Some(true), [0.0; 6]);
        }
        let mut csv = vec![];
        t.csv(&mut csv).unwrap();
        let text = String::from_utf8(csv).unwrap();
        assert_eq!(text.lines().count(), KEEP + 1);
        assert!(text.lines().nth(1).unwrap().starts_with("4,"));
        assert!(text.lines().last().unwrap().starts_with(&format!("{},", KEEP + 3)));
    }
}
