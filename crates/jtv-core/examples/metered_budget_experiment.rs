// SPDX-License-Identifier: MPL-2.0
//! Trial for ADR-0024: one purse, checked ahead where sizes are known and
//! metered while running where they are not.
//!
//! This is a toy language, not JtV's checker or interpreter. Every generated
//! program settles a token before reusing it, and both sides of a branch leave
//! the same tokens live (ADR-0023 D5).
//!
//! Run with `cargo run --release -p jtv-core --example metered_budget_experiment`.

const TOKENS: usize = 3;
const PURSE: u64 = 200;
const PROGRAMS: u64 = 200_000;

enum Step {
    /// Token, size known to the checker, real size.
    Bind(usize, Option<u64>, u64),
    Settle(usize),
    If(Vec<Step>, Vec<Step>),
    Loop(u64, Vec<Step>),
    Add(i64),
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
}

type Live = [bool; TOKENS];
type Held = [u64; TOKENS];

fn bind(rng: &mut Rng, token: usize, unknown: u64) -> Step {
    let real = 1 + rng.below(128);
    let known = (rng.below(100) >= unknown).then_some(real);
    Step::Bind(token, known, real)
}

fn generate(rng: &mut Rng, live: &mut Live, depth: u32, unknown: u64) -> Vec<Step> {
    let mut steps = Vec::new();
    for _ in 0..1 + rng.below(4) {
        match rng.below(6) {
            0 | 1 => {
                let token = rng.below(TOKENS as u64) as usize;
                if live[token] {
                    steps.push(Step::Settle(token));
                } else {
                    steps.push(bind(rng, token, unknown));
                }
                live[token] = !live[token];
            }
            2 => steps.push(Step::Add(rng.below(9) as i64)),
            3 if depth > 0 => {
                let left = balanced(rng, *live, depth - 1, unknown);
                let right = balanced(rng, *live, depth - 1, unknown);
                steps.push(Step::If(left, right));
            }
            4 if depth > 0 => {
                let body = balanced(rng, *live, depth - 1, unknown);
                steps.push(Step::Loop(rng.below(4), body));
            }
            _ => steps.push(Step::Add(1)),
        }
    }
    steps
}

/// Steps that leave exactly the tokens live that were live before them.
fn balanced(rng: &mut Rng, before: Live, depth: u32, unknown: u64) -> Vec<Step> {
    let mut live = before;
    let mut steps = generate(rng, &mut live, depth, unknown);
    for token in 0..TOKENS {
        match (live[token], before[token]) {
            (true, false) => steps.push(Step::Settle(token)),
            (false, true) => steps.push(bind(rng, token, unknown)),
            _ => {}
        }
    }
    steps
}

/// The most the known sizes can hold at once. Sets `unknown` if any size is not known.
fn known_peak(steps: &[Step], held: &mut Held, unknown: &mut bool) -> u64 {
    let mut most: u64 = held.iter().sum();
    for step in steps {
        let here = match step {
            Step::Bind(token, known, _) => {
                held[*token] = known.unwrap_or(0);
                *unknown |= known.is_none();
                held.iter().sum()
            }
            Step::Settle(token) => {
                held[*token] = 0;
                0
            }
            Step::Add(_) => 0,
            Step::If(left, right) => {
                let mut other = *held;
                let a = known_peak(left, held, unknown);
                let b = known_peak(right, &mut other, unknown);
                widen(held, &other);
                a.max(b)
            }
            Step::Loop(_, body) => loop_peak(body, held, unknown),
        };
        most = most.max(here);
    }
    most
}

fn loop_peak(body: &[Step], held: &mut Held, unknown: &mut bool) -> u64 {
    let mut most = 0;
    loop {
        let before = *held;
        let mut after = before;
        most = most.max(known_peak(body, &mut after, unknown));
        widen(held, &after);
        if *held == before {
            return most;
        }
    }
}

fn widen(held: &mut Held, other: &Held) {
    for (mine, theirs) in held.iter_mut().zip(other) {
        *mine = (*mine).max(*theirs);
    }
}

#[derive(Clone, Copy)]
enum Meter {
    Off,
    /// Compare everything held with the purse at each bind.
    Whole,
    /// Set the known peak aside; compare only unknown sizes with what is left.
    Reserve(u64),
}

struct Run {
    rng: Rng,
    meter: Meter,
    held: Held,
    metered: Live,
    answer: i64,
    most: u64,
    tests: u64,
}

impl Run {
    fn new(seed: u64, meter: Meter) -> Self {
        Run {
            rng: Rng(seed),
            meter,
            held: [0; TOKENS],
            metered: [false; TOKENS],
            answer: 0,
            most: 0,
            tests: 0,
        }
    }

    /// Asked before the token is bound, so a stop leaves nothing half done.
    fn fits(&mut self, known: Option<u64>, real: u64) -> bool {
        match self.meter {
            Meter::Off => true,
            Meter::Whole => {
                self.tests += 1;
                self.held.iter().sum::<u64>() + real <= PURSE
            }
            Meter::Reserve(_) if known.is_some() => true,
            Meter::Reserve(left) => {
                self.tests += 1;
                let used: u64 = (0..TOKENS)
                    .filter(|&t| self.metered[t])
                    .map(|t| self.held[t])
                    .sum();
                used + real <= left
            }
        }
    }

    /// Returns false if the meter stopped the program.
    fn go(&mut self, steps: &[Step]) -> bool {
        for step in steps {
            match step {
                Step::Bind(token, known, real) => {
                    if !self.fits(*known, *real) {
                        return false;
                    }
                    self.held[*token] = *real;
                    self.metered[*token] = known.is_none();
                    self.most = self.most.max(self.held.iter().sum());
                    self.answer = self.answer * 3 + *real as i64 % 7;
                }
                Step::Settle(token) => {
                    self.held[*token] = 0;
                    self.metered[*token] = false;
                    self.answer += 1;
                }
                Step::Add(n) => self.answer = self.answer * 2 + n,
                Step::If(left, right) => {
                    let side = if self.rng.below(2) == 0 { left } else { right };
                    if !self.go(side) {
                        return false;
                    }
                }
                Step::Loop(turns, body) => {
                    for _ in 0..*turns {
                        if !self.go(body) {
                            return false;
                        }
                    }
                }
            }
            self.answer &= 0xffff_ffff;
        }
        true
    }
}

#[derive(Default)]
struct Tally {
    refused: u64,
    ahead: u64,
    too_big: u64,
    stopped: [u64; 2],
    tests: [u64; 2],
}

fn trial(unknown: u64) -> Tally {
    let mut rng = Rng(88_172_645_463_325_252 + unknown);
    let mut tally = Tally::default();
    for _ in 0..PROGRAMS {
        let program = generate(&mut rng, &mut [false; TOKENS], 3, unknown);
        let mut any_unknown = false;
        let peak = known_peak(&program, &mut [0; TOKENS], &mut any_unknown);
        if peak > PURSE {
            tally.refused += 1;
            continue;
        }
        tally.ahead += u64::from(!any_unknown);

        let seed = rng.below(1 << 40) + 1;
        let mut plain = Run::new(seed, Meter::Off);
        plain.go(&program);
        let too_big = plain.most > PURSE;
        tally.too_big += u64::from(too_big);
        assert!(any_unknown || !too_big, "checked ahead, yet overspent");

        for (i, meter) in [Meter::Whole, Meter::Reserve(PURSE - peak)]
            .into_iter()
            .enumerate()
        {
            let mut run = Run::new(seed, meter);
            let finished = run.go(&program);
            assert!(run.most <= PURSE, "metered, yet overspent");
            assert!(
                !finished || run.answer == plain.answer,
                "the meter changed an answer"
            );
            assert!(
                any_unknown || finished,
                "checked ahead, yet the meter stopped it"
            );
            assert!(i == 1 || finished != too_big, "the whole meter misjudged");
            tally.stopped[i] += u64::from(!finished);
            tally.tests[i] += run.tests;
        }
    }
    tally
}

fn main() {
    println!("unknown | refused | all checked | really   | stopped by      | tests per run");
    println!("sizes   | ahead   | ahead       | too big  | whole  reserve  | whole  reserve");
    for unknown in [0, 20, 50, 100] {
        let t = trial(unknown);
        let runs = (PROGRAMS - t.refused) as f64;
        println!(
            "{unknown:>6}% | {:>7} | {:>11} | {:>8} | {:>6} {:>8} | {:>5.2} {:>8.2}",
            t.refused,
            t.ahead,
            t.too_big,
            t.stopped[0],
            t.stopped[1],
            t.tests[0] as f64 / runs,
            t.tests[1] as f64 / runs,
        );
    }
    println!("No run overspent, and no finished run changed its answer.");
}
