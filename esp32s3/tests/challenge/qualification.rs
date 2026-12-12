//! EX280. Change scheduling at fixed costs separately from changing the assumptions.
use super::*;
use esp32s3::{bus::FlashTiming,service::{self,Profile}};

#[derive(Debug,Clone,Copy)]
pub(super) enum Mode { Fast, Fine, Step, Batch(u32), Double, DoubleFine, Service, Fill, Beat, Trap, Wire, Delayed }

struct One;
impl emu_core::CostModel for One {
    fn lifecycle(&mut self,_:&emu_core::LifecycleFacts) -> Result<(),String> { Ok(()) }
    fn cycles(&mut self,_:&emu_core::ExecutionFacts<'_>) -> Result<u32,String> { Ok(1) }
}

impl Mode {
    pub(super) fn start(self, m:&mut Machine) -> Timeline {
        if let Self::Batch(q) = self { return Timeline::batched(m,1,q).unwrap(); }
        if let Self::Step = self {
            m.set_cost_model(Box::new(One)).unwrap();
            return Timeline { single_tick:true,..Default::default() };
        }
        if !matches!(self,Self::Fast | Self::Fine | Self::Double | Self::DoubleFine) {
            let mut profile = Profile::payload_only();
            if matches!(self,Self::Fill | Self::Delayed) { profile.memory.flash.latency = 48; }
            if matches!(self,Self::Beat | Self::Delayed) { profile.dma_sram.cycles_per_beat = 6; }
            if matches!(self,Self::Trap | Self::Delayed) { profile.trap = 6; }
            if matches!(self,Self::Wire | Self::Delayed) { profile.wire_first = true; }
            service::attach(m,profile).unwrap();
            return Timeline { single_tick:true,..Default::default() };
        }
        let fine = matches!(self,Self::Fine | Self::DoubleFine);
        let cpi = if matches!(self,Self::Double | Self::DoubleFine) { 2 } else { 1 };
        let mut t = Timeline::batched(m,cpi,if fine {1} else {64}).unwrap();
        t.single_tick = fine;
        t
    }
}

#[derive(Debug)]
pub(super) struct Observation {
    pub counts:Counts, pub base:u64, pub elapsed:u64,
    pub milestones:[u64;4], pub last_busy:u64, pub overlap:usize, pub frames:u64,
    pub fifo:u64, pub rates:[u64;6], pub gaps:String, pub commits:usize,
    pub fills:u64, pub wait:u64, pub wall:u128,
}

impl Observation {
    fn check_retention(&self, other:&Self) {
        assert_eq!((&self.counts,&self.gaps,self.fifo,self.commits,self.frames),
                   (&other.counts,&other.gaps,other.fifo,other.commits,other.frames),
                   "retained events changed, restrict the acceleration claim and rerun EX280");
        // Group ties at the actual polling resolution. Never infer order between polls.
        assert_eq!(self.milestones.map(|t|t/(MS/10)),other.milestones.map(|t|t/(MS/10)),
                   "recheck flash, DMA and DFS ordering with finer observations");
    }
    fn record(&self, case:&str, mode:Mode) {
        let [busy,dma,dfs,commit] = self.milestones;
        println!("EX280,{case},{mode:?},{},{},{},{},{},{},{busy},{dma},{dfs},{commit},{},{},{},{},{},{},{},{},{},{}",
            self.base,self.elapsed,self.counts.pulses,self.counts.irq,self.gaps,self.fifo,
            self.last_busy,self.overlap,self.commits,self.rates[2],self.rates[3],self.frames,self.fills,self.wait,
            self.wall,self.rates.iter().sum::<u64>());
    }
}

fn trial(case:&str, mode:Mode) -> Observation {
    let unit = match case {
        "slow" | "slow-late" => Unit { flash:FlashTiming::SLOW,..Unit::default() },
        "rc" => Unit { rc_slow_hz:125_000,rc_fast_hz:16_000_000,..Unit::default() },
        "imu" => Unit { imu_ready_us:10_000,..Unit::default() },
        "combined" => Unit { flash:FlashTiming::SLOW,rc_slow_hz:125_000,rc_fast_hz:16_000_000,
            imu_ready_us:10_000,l2_mv:3100,falling:0.4,rising:0.65,..Unit::default() },
        "idle" | "early" | "late" | "edge" | "phase" | "wrong" => Unit::default(),
        _ => panic!("add an explicit EX280 specimen for {case}")
    };
    let delay = match case {
        "late" | "slow-late" => 6*MS,
        "edge" => 29*MS/10,
        "phase" => MS+MS/8,
        _ => MS
    };
    let wrong = case=="wrong";
    let s = observe(if wrong {"wrong"} else {"mixed"},!wrong && case!="idle",Start::Relative(delay),unit,mode);
    s.record(case,mode);
    assert_eq!(s.counts.pulses,if wrong {0} else {120},"{case} {mode:?} check the PCNT route");
    if wrong || case=="idle" { assert_eq!(s.counts.irq,120); }
    s
}

#[test]
#[ignore="needs EX279 mixed and wrong builds and S3 ROM"]
fn external_refinement() {
    for case in ["early","idle","phase","edge","late","slow","slow-late","rc","imu","combined","wrong"] {
        let fast = trial(case,Mode::Fast);
        let fine = trial(case,Mode::Fine);
        fast.check_retention(&fine);
        if case=="slow-late" { assert!(fine.counts.irq<120,"recheck slow flash coverage at 6 ms"); }
        if case=="late" { assert_eq!(fine.counts.irq,120); }
    }
}

#[test]
#[ignore="needs EX279 mixed build and S3 ROM"]
fn external_double() {
    for case in ["early","idle"] {
        trial(case,Mode::Double).check_retention(&trial(case,Mode::DoubleFine));
    }
}

#[test]
#[ignore="needs EX279 mixed build and S3 ROM"]
fn external_service() {
    for mode in [Mode::Service,Mode::Fill,Mode::Beat,Mode::Trap,Mode::Wire,Mode::Delayed] {
        let s = trial("early",mode);
        assert!(s.fills>0);
    }
}

#[test]
#[ignore="needs EX279 mixed build and S3 ROM"]
fn external_bracket() {
    for mode in [Mode::Fast,Mode::Fine] {
        let at = |delay| {
            let s = observe("mixed",true,Start::Absolute(68_880_001+delay),Unit::default(),mode);
            s.record(&format!("start{delay}"),mode);
            assert_eq!(s.counts.pulses,120);
            s.counts.irq
        };
        let (mut a,mut b) = (MS,MS+MS/8);
        let left = at(a);
        assert_ne!(left,at(b));
        while b-a>1 {
            let mid = (a+b)/2;
            if at(mid)==left { a=mid; } else { b=mid; }
        }
        println!("BRACKET,{mode:?},{a},{b}");
    }
}

#[test]
#[ignore="needs EX279 IDF GPIO and mixed builds and S3 ROM"]
fn external_controls() {
    assert_eq!(gpio_example(Mode::Fast),gpio_example(Mode::Fine));
    for mode in [Mode::Fast,Mode::Fine] { sensor_timeout(mode); }
}

#[test]
#[ignore="needs both EX279 sticky builds and S3 ROM"]
fn external_frame_and_tone() {
    assert_eq!(sticky(Mode::Fast),sticky(Mode::Fine));
}

fn phase(delay:u64,mode:Mode) -> Observation {
    let s = observe("mixed",true,Start::Absolute(68_880_001+delay),Unit::default(),mode);
    s.record(&format!("cross{delay}"),mode);
    assert_eq!(s.counts.pulses,120);
    s
}

#[test]
#[ignore="needs EX279 mixed build and S3 ROM"]
fn external_cross() {
    for delay in [240355,240356,240468,240589,240590] {
        let fast = phase(delay,Mode::Fast);
        let fine = phase(delay,Mode::Fine);
        assert_eq!(fast.base,fine.base,"recheck the EX280 stimulus anchor");
        println!("AGREE,{delay},{}",fast.counts==fine.counts && fast.gaps==fine.gaps);
    }
}

#[test]
#[ignore="needs EX279 mixed build and S3 ROM"]
fn external_tiebreaker() {
    let reference = phase(240468,Mode::Fine);
    phase(240468,Mode::Step).check_retention(&reference);
    for mode in [Mode::Batch(2),Mode::Batch(4),Mode::Batch(8),Mode::Batch(16),Mode::Batch(32)] {
        phase(240468,mode);
    }
}
