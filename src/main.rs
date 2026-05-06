use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    execute, queue,
    style::{
        Attribute, Color, Print, ResetColor, SetAttribute, SetBackgroundColor, SetForegroundColor,
    },
    terminal::{
        self, disable_raw_mode, enable_raw_mode, Clear, ClearType, EnterAlternateScreen,
        LeaveAlternateScreen,
    },
};
use std::{
    io::{self, Write},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

//═══════════════════════════════════════════════════════════════════════
//                              TUNING
//═══════════════════════════════════════════════════════════════════════
// Three difficulty presets. Switch on the title screen with ← →
// or via CLI:      dino relaxed   |   dino standard   |   dino brutal
//
// Fields: gravity         (cells/s²)
//         jump_velocity   (cells/s, negative = upward)
//         initial_speed   (cells/s at game start)
//         speed_increment (cells/s² acceleration)
//         max_speed       (cells/s, cap)

#[derive(Clone, Copy)]
struct Params {
    gravity: f32,
    jump_velocity: f32,
    initial_speed: f32,
    speed_increment: f32,
    max_speed: f32,
}

const RELAXED: Params = Params {
    gravity: 90.0,
    jump_velocity: -38.0,
    initial_speed: 22.0,
    speed_increment: 0.4,
    max_speed: 55.0,
};
const STANDARD: Params = Params {
    gravity: 130.0,
    jump_velocity: -42.0,
    initial_speed: 32.0,
    speed_increment: 0.7,
    max_speed: 80.0,
};
const BRUTAL: Params = Params {
    gravity: 170.0,
    jump_velocity: -46.0,
    initial_speed: 40.0,
    speed_increment: 1.1,
    max_speed: 110.0,
};

// Same across all difficulties:
const FAST_FALL: f32 = 90.0; // boost on ↓ while airborne
const DUCK_DURATION: f32 = 0.6; // seconds a duck-tap stays active

// ─── LAYOUT & DISPLAY ─────────────────────────────────────────────────
const DINO_X: u16 = 6; // fixed x-column of the dino
const GROUND_OFFSET: u16 = 3; // ground line = terminal height − offset
const MIN_WIDTH: u16 = 60; // minimum terminal width
const MIN_HEIGHT: u16 = 14; // minimum terminal height
const TARGET_FPS: u64 = 60;
const FRAME_DURATION: Duration = Duration::from_nanos(1_000_000_000 / TARGET_FPS);

//═══════════════════════════════════════════════════════════════════════

#[derive(Clone, Copy, PartialEq)]
enum Difficulty {
    Relaxed,
    Standard,
    Brutal,
}

impl Difficulty {
    const ALL: [Difficulty; 3] = [
        Difficulty::Relaxed,
        Difficulty::Standard,
        Difficulty::Brutal,
    ];

    fn label(self) -> &'static str {
        match self {
            Difficulty::Relaxed => "RELAXED",
            Difficulty::Standard => "STANDARD",
            Difficulty::Brutal => "BRUTAL",
        }
    }

    fn params(self) -> Params {
        match self {
            Difficulty::Relaxed => RELAXED,
            Difficulty::Standard => STANDARD,
            Difficulty::Brutal => BRUTAL,
        }
    }

    fn index(self) -> usize {
        match self {
            Difficulty::Relaxed => 0,
            Difficulty::Standard => 1,
            Difficulty::Brutal => 2,
        }
    }

    fn prev(self) -> Self {
        // Wraps around: Relaxed ← Standard ← Brutal ← Relaxed
        match self {
            Difficulty::Relaxed => Difficulty::Brutal,
            Difficulty::Standard => Difficulty::Relaxed,
            Difficulty::Brutal => Difficulty::Standard,
        }
    }

    fn next(self) -> Self {
        match self {
            Difficulty::Relaxed => Difficulty::Standard,
            Difficulty::Standard => Difficulty::Brutal,
            Difficulty::Brutal => Difficulty::Relaxed,
        }
    }

    fn from_arg(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "relaxed" | "easy" | "r" | "1" => Some(Difficulty::Relaxed),
            "standard" | "normal" | "default" | "s" | "2" => Some(Difficulty::Standard),
            "brutal" | "hard" | "b" | "3" => Some(Difficulty::Brutal),
            _ => None,
        }
    }
}

const DINO_HEIGHT: usize = 5;
const DINO_RUN_A: [&str; DINO_HEIGHT] =
    ["    ████", "    ██▀▀", "▄   ███▀", "▀█████▀ ", "  ▀  █  "];
const DINO_RUN_B: [&str; DINO_HEIGHT] =
    ["    ████", "    ██▀▀", "▄   ███▀", "▀█████▀ ", "  █  ▀  "];
const DINO_JUMP: [&str; DINO_HEIGHT] = ["    ████", "    ██▀▀", "▄   ███▀", "▀█████▀ ", "  ▀█▀█  "];
const DINO_DEAD: [&str; DINO_HEIGHT] = ["    ████", "    ██▀▀", "▄   ██x▀", "▀█████▀ ", "  ▀█▀█  "];

const DUCK_HEIGHT: usize = 3;
const DUCK_RUN_A: [&str; DUCK_HEIGHT] = ["         ", "▄▄▄▄▄ ███", "▀█▀█▀▀█▀ "];
const DUCK_RUN_B: [&str; DUCK_HEIGHT] = ["         ", "▄▄▄▄▄ ███", "▀█▀▀█▀█▀ "];

const CACTUS_S: [&str; 3] = ["  █  ", " ███ ", "  █  "];
const CACTUS_L: [&str; 4] = ["  █  ", "█▄█▄█", " ▀█▀ ", "  █  "];

// ─── ASCII BANNERS ────────────────────────────────────────────────────
// Hand-rendered block-letter title and game-over banners, 5 rows tall.
// TTY-REX = 39 wide, GAME OVER = 49 wide.
const TITLE_ART: [&str; 5] = [
    "█████ █████ █   █     ████  █████ █   █",
    "  █     █    █ █      █   █ █      █ █ ",
    "  █     █     █   ███ ████  ████    █  ",
    "  █     █     █       █  █  █      █ █ ",
    "  █     █     █       █   █ █████ █   █",
];
const GAME_OVER_ART: [&str; 5] = [
    "█████ █████ █   █ █████   █████ █   █ █████ ████ ",
    "█     █   █ ██ ██ █       █   █ █   █ █     █   █",
    "█  ██ █████ █ █ █ ████    █   █ █   █ ████  ████ ",
    "█   █ █   █ █   █ █       █   █  █ █  █     █  █ ",
    "█████ █   █ █   █ █████   █████   █   █████ █   █",
];

// Pterodactyls in two flight heights, each with a clearly distinct silhouette
// so the player can read which one is incoming at a glance:
//
//   LOW  — wide body, wings stretched out. Sits at the running dino's head
//          height; you must DUCK to pass safely.
//   HIGH — smaller, V-shaped wings raised. Flies several rows above; only
//          collides while you're airborne, so DON'T panic-jump under one.
const BIRD_HEIGHT: usize = 2;

const LOW_BIRD_A: [&str; BIRD_HEIGHT] = ["▄    ▄", " ▀██▀ "];
const LOW_BIRD_B: [&str; BIRD_HEIGHT] = [" ▄  ▄ ", "▀████▀"];

const HIGH_BIRD_A: [&str; BIRD_HEIGHT] = ["▙  ▟", " ▀▀ "];
const HIGH_BIRD_B: [&str; BIRD_HEIGHT] = [" ▙▟ ", "▀  ▀"];

// Distance from the ground line up to each bird's TOP row.
// LOW (5)  = exactly at the running dino's head; ducking dino (3 tall) clears.
// HIGH (8) = above the standing dino; only the jump arc reaches it.
const LOW_BIRD_TOP_ABOVE_GROUND: u16 = 5;
const HIGH_BIRD_TOP_ABOVE_GROUND: u16 = 8;

// Score threshold below which only cacti spawn. Lower = birds appear sooner.
const BIRD_UNLOCK_SCORE: u32 = 50;
// Probability of any bird among newly spawned obstacles (after unlock).
const BIRD_SPAWN_CHANCE: f32 = 0.40;
// Of those bird spawns, what fraction is the LOW (duck-required) variant.
// The rest become HIGH; LOW is the more interesting mechanic, so it dominates.
const LOW_BIRD_FRACTION: f32 = 0.65;

// ─── CLOUDS ───────────────────────────────────────────────────────────
// Three sizes (small/medium/large) for depth layering.
const CLOUD_SMALL: [&str; 2] = ["  __  ", " (__) "];
const CLOUD_MEDIUM: [&str; 3] = ["   ___    ", " _(   )_  ", "(_______) "];
const CLOUD_LARGE: [&str; 3] = ["    _____     ", "  _(     )_   ", " (_________)  "];

const CLOUDS: &[&[&str]] = &[&CLOUD_SMALL, &CLOUD_MEDIUM, &CLOUD_LARGE];
// Parallax factor: smaller clouds (= farther away) drift more slowly.
const CLOUD_PARALLAX: [f32; 3] = [0.10, 0.18, 0.28];

struct Cloud {
    x: f32,
    y: u16,
    variant: usize,
}

impl Cloud {
    fn sprite(&self) -> &'static [&'static str] {
        CLOUDS[self.variant]
    }
    fn width(&self) -> u16 {
        self.sprite()
            .iter()
            .map(|s| s.chars().count())
            .max()
            .unwrap_or(0) as u16
    }
    fn height(&self) -> u16 {
        self.sprite().len() as u16
    }
    fn parallax(&self) -> f32 {
        CLOUD_PARALLAX[self.variant]
    }
}

#[derive(Clone, Copy, PartialEq)]
enum ObstacleKind {
    CactusSmall,
    CactusLarge,
    BirdLow,
    BirdHigh,
}

struct Obstacle {
    x: f32,
    kind: ObstacleKind,
    // Random phase used by the bird-bobbing animation so each bird's sine
    // wave is offset from the others. Cacti ignore this field.
    bob_phase: f32,
}

// Tight axis-aligned bounding box of a multi-row sprite, computed from the
// actual non-whitespace cells. Returns (x_min, x_end, y_min, y_end) as a
// half-open interval [start, end). An entirely empty sprite returns
// (0, 0, 0, 0), which collides with nothing.
fn tight_bbox(sprite: &[&str]) -> (i32, i32, i32, i32) {
    let mut x_min = i32::MAX;
    let mut x_max = i32::MIN;
    let mut y_min = i32::MAX;
    let mut y_max = i32::MIN;
    for (y, row) in sprite.iter().enumerate() {
        for (x, c) in row.chars().enumerate() {
            if !c.is_whitespace() {
                let xi = x as i32;
                let yi = y as i32;
                if xi < x_min {
                    x_min = xi;
                }
                if xi > x_max {
                    x_max = xi;
                }
                if yi < y_min {
                    y_min = yi;
                }
                if yi > y_max {
                    y_max = yi;
                }
            }
        }
    }
    if x_min == i32::MAX {
        (0, 0, 0, 0)
    } else {
        (x_min, x_max + 1, y_min, y_max + 1)
    }
}

impl Obstacle {
    // Birds are animated: their sprite alternates with the global elapsed time.
    // Cacti are static and ignore `elapsed`. The HIGH bird flaps slightly slower
    // than the LOW bird, suggesting it's farther away.
    fn sprite_at(&self, elapsed: f32) -> &'static [&'static str] {
        match self.kind {
            ObstacleKind::CactusSmall => &CACTUS_S,
            ObstacleKind::CactusLarge => &CACTUS_L,
            ObstacleKind::BirdLow => {
                if ((elapsed * 5.0) as u32) % 2 == 0 {
                    &LOW_BIRD_A
                } else {
                    &LOW_BIRD_B
                }
            }
            ObstacleKind::BirdHigh => {
                if ((elapsed * 3.5) as u32) % 2 == 0 {
                    &HIGH_BIRD_A
                } else {
                    &HIGH_BIRD_B
                }
            }
        }
    }
    fn width(&self) -> u16 {
        // Both frames of an animated obstacle have the same dimensions,
        // so frame A is canonical.
        self.sprite_at(0.0)
            .iter()
            .map(|s| s.chars().count())
            .max()
            .unwrap_or(0) as u16
    }
    fn height(&self) -> u16 {
        self.sprite_at(0.0).len() as u16
    }
    // Top row of the obstacle on the playfield. Cacti sit on the ground;
    // birds float at fixed heights above it.
    fn top_y(&self, ground_y: u16) -> u16 {
        match self.kind {
            ObstacleKind::CactusSmall | ObstacleKind::CactusLarge => {
                ground_y.saturating_sub(self.height())
            }
            ObstacleKind::BirdLow => ground_y.saturating_sub(LOW_BIRD_TOP_ABOVE_GROUND),
            ObstacleKind::BirdHigh => ground_y.saturating_sub(HIGH_BIRD_TOP_ABOVE_GROUND),
        }
    }
}

struct Game {
    width: u16,
    height: u16,
    ground_y: u16,
    dino_y: f32,
    dino_vy: f32,
    ducking: bool,
    duck_until: f32,
    speed: f32,
    obstacles: Vec<Obstacle>,
    score: f32,
    high_score: u32,
    time_since_spawn: f32,
    spawn_interval: f32,
    game_over: bool,
    started: bool,
    elapsed: f32,
    rng_state: u32,
    clouds: Vec<Cloud>,
    time_since_cloud: f32,
    cloud_interval: f32,
    selected_difficulty: Difficulty,
    params: Params,
    // Most-recent finished runs, newest first. Capped at HISTORY_MAX entries.
    // The HUD shows recent_scores[0] as "LAST" with older entries below.
    recent_scores: Vec<u32>,
}

// Maximum number of past run scores kept in the right-side history list.
const HISTORY_MAX: usize = 7;

impl Game {
    // `start_running = true` skips the title screen and begins gameplay
    // immediately — used when restarting after a game over so the player
    // doesn't have to re-confirm the (already locked) difficulty.
    fn new(
        w: u16,
        h: u16,
        high_score: u32,
        difficulty: Difficulty,
        start_running: bool,
        recent_scores: Vec<u32>,
    ) -> Self {
        let ground_y = h.saturating_sub(GROUND_OFFSET);
        let dino_top = (ground_y as f32) - (DINO_HEIGHT as f32);
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| (d.as_secs() as u32) ^ d.subsec_nanos())
            .unwrap_or(0xDEAD_BEEF)
            | 1;
        let params = difficulty.params();
        let mut g = Self {
            width: w,
            height: h,
            ground_y,
            dino_y: dino_top,
            dino_vy: 0.0,
            ducking: false,
            duck_until: 0.0,
            speed: params.initial_speed,
            obstacles: Vec::new(),
            score: 0.0,
            high_score,
            time_since_spawn: 0.0,
            spawn_interval: 1.5,
            game_over: false,
            started: start_running,
            elapsed: 0.0,
            rng_state: seed,
            clouds: Vec::new(),
            time_since_cloud: 0.0,
            cloud_interval: 1.5,
            selected_difficulty: difficulty,
            params,
            recent_scores,
        };
        // Pre-spawn a few clouds across the screen so the sky
        // doesn't start out empty.
        for i in 0..4 {
            let x = (w as f32) * (0.05 + i as f32 * 0.27);
            g.spawn_cloud_at(x);
        }
        g
    }

    fn spawn_cloud_at(&mut self, x: f32) {
        let variant = (self.rand() % CLOUDS.len() as u32) as usize;
        let h = CLOUDS[variant].len() as u16;
        // Place clouds in the upper third, with some clearance from the ground.
        let upper_limit = (self.ground_y / 2).max(h + 1);
        let y_max = upper_limit.saturating_sub(h);
        let y = if y_max == 0 {
            0
        } else {
            (self.rand() % y_max as u32) as u16
        };
        self.clouds.push(Cloud { x, y, variant });
    }

    fn update_clouds(&mut self, dt: f32, world_speed: f32) {
        for c in &mut self.clouds {
            c.x -= world_speed * c.parallax() * dt;
        }
        self.clouds.retain(|c| c.x + c.width() as f32 > 0.0);

        self.time_since_cloud += dt;
        if self.time_since_cloud >= self.cloud_interval && self.clouds.len() < 5 {
            self.time_since_cloud = 0.0;
            self.cloud_interval = 1.0 + self.rand_f() * 2.5;
            let x = self.width as f32 + 2.0 + self.rand_f() * 6.0;
            self.spawn_cloud_at(x);
        }
    }

    fn rand(&mut self) -> u32 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng_state = x;
        x
    }

    fn rand_f(&mut self) -> f32 {
        self.rand() as f32 / u32::MAX as f32
    }

    fn dino_top_when_grounded(&self) -> f32 {
        let h = if self.ducking {
            DUCK_HEIGHT
        } else {
            DINO_HEIGHT
        };
        (self.ground_y as f32) - h as f32
    }

    fn is_grounded(&self) -> bool {
        let g = self.dino_top_when_grounded();
        (self.dino_y - g).abs() < 0.5 && self.dino_vy >= 0.0
    }

    fn jump(&mut self) {
        if self.is_grounded() && !self.game_over {
            self.dino_vy = self.params.jump_velocity;
            self.ducking = false;
        }
    }

    fn set_difficulty(&mut self, d: Difficulty) {
        self.selected_difficulty = d;
        self.params = d.params();
        // While we haven't started yet, pick up the new initial speed.
        if !self.started {
            self.speed = self.params.initial_speed;
        }
    }

    fn duck(&mut self) {
        if self.game_over {
            return;
        }
        if self.is_grounded() {
            self.ducking = true;
            self.duck_until = self.elapsed + DUCK_DURATION;
        } else {
            self.dino_vy += FAST_FALL * 0.04;
        }
    }

    fn update(&mut self, dt: f32) {
        self.elapsed += dt;
        if !self.started || self.game_over {
            // Gentle drift on title and game-over screens.
            self.update_clouds(dt, self.params.initial_speed * 0.5);
            return;
        }

        if self.speed < self.params.max_speed {
            self.speed += self.params.speed_increment * dt;
        }
        self.score += self.speed * dt * 0.5;

        if self.ducking && self.elapsed > self.duck_until {
            self.ducking = false;
        }

        let ground_top = self.dino_top_when_grounded();
        if self.ducking && (self.dino_y - ground_top).abs() < 0.5 {
            self.dino_vy = 0.0;
            self.dino_y = ground_top;
        } else {
            self.dino_vy += self.params.gravity * dt;
            self.dino_y += self.dino_vy * dt;
            // Snap to ground only when actually descending or resting.
            // Without the vy guard, a jump that started from a duck pose
            // (dy below the running ground_top, vy negative) would be
            // canceled here in the very same frame.
            if self.dino_y >= ground_top && self.dino_vy >= 0.0 {
                self.dino_y = ground_top;
                self.dino_vy = 0.0;
            }
        }

        for o in &mut self.obstacles {
            o.x -= self.speed * dt;
        }
        self.obstacles.retain(|o| o.x + o.width() as f32 > 0.0);

        self.time_since_spawn += dt;
        if self.time_since_spawn >= self.spawn_interval {
            self.time_since_spawn = 0.0;
            let speed_factor = ((self.speed - self.params.initial_speed)
                / (self.params.max_speed - self.params.initial_speed))
                .clamp(0.0, 1.0);
            let min_int = 1.4 - speed_factor * 0.6;
            let max_int = min_int + 1.2;
            self.spawn_interval = min_int + self.rand_f() * (max_int - min_int);

            // Birds unlock once the player has settled into the game,
            // then mix in at a fixed probability among new obstacles. When
            // a bird is rolled, pick LOW (forces duck) vs HIGH (jump trap).
            let kind =
                if self.score as u32 >= BIRD_UNLOCK_SCORE && self.rand_f() < BIRD_SPAWN_CHANCE {
                    if self.rand_f() < LOW_BIRD_FRACTION {
                        ObstacleKind::BirdLow
                    } else {
                        ObstacleKind::BirdHigh
                    }
                } else if self.rand_f() < 0.55 {
                    ObstacleKind::CactusSmall
                } else {
                    ObstacleKind::CactusLarge
                };
            let bob_phase = self.rand_f() * std::f32::consts::TAU;
            self.obstacles.push(Obstacle {
                x: self.width as f32 + 1.0,
                kind,
                bob_phase,
            });
        }

        self.update_clouds(dt, self.speed);

        if self.check_collision() {
            self.game_over = true;
            let final_score = self.score as u32;
            if final_score > self.high_score {
                self.high_score = final_score;
            }
            // Push to the run-history list so HUD updates immediately on
            // the game-over screen. Newest entry first; cap at HISTORY_MAX.
            self.recent_scores.insert(0, final_score);
            self.recent_scores.truncate(HISTORY_MAX);
        }
    }

    fn dino_sprite(&self) -> &'static [&'static str] {
        if self.game_over {
            &DINO_DEAD
        } else if !self.is_grounded() {
            &DINO_JUMP
        } else if self.ducking {
            if ((self.elapsed * 8.0) as u32) % 2 == 0 {
                &DUCK_RUN_A
            } else {
                &DUCK_RUN_B
            }
        } else if ((self.elapsed * 10.0) as u32) % 2 == 0 {
            &DINO_RUN_A
        } else {
            &DINO_RUN_B
        }
    }

    fn check_collision(&self) -> bool {
        // Both the dino and every obstacle use a tight bbox computed from
        // their actual non-whitespace cells. No more per-kind heuristics
        // (insets, top-row skips) — the bbox IS the visible silhouette.
        let dino = self.dino_sprite();
        let (dx_min, dx_max, dy_min, dy_max) = tight_bbox(dino);
        if dx_min == dx_max {
            return false;
        }
        let dx = DINO_X as i32;
        let dy = self.dino_y as i32;
        let dx0 = dx + dx_min;
        let dx1 = dx + dx_max;
        let dy0 = dy + dy_min;
        let dy1 = dy + dy_max;

        for o in &self.obstacles {
            // Bobbing on birds is purely visual — collision uses the
            // nominal top_y, never the bobbed render offset.
            let sprite = o.sprite_at(self.elapsed);
            let (ox_min, ox_max, oy_min, oy_max) = tight_bbox(sprite);
            if ox_min == ox_max {
                continue;
            }
            let ox = o.x as i32;
            let oy = o.top_y(self.ground_y) as i32;
            let ox0 = ox + ox_min;
            let ox1 = ox + ox_max;
            let oy0 = oy + oy_min;
            let oy1 = oy + oy_max;

            if dx0 < ox1 && dx1 > ox0 && dy0 < oy1 && dy1 > oy0 {
                return true;
            }
        }
        false
    }

    fn render<W: Write>(&self, stdout: &mut W) -> io::Result<()> {
        // Fixed theme: white background + dark foreground colors (ANSI only).
        // This keeps the display readable regardless of the user's terminal
        // theme and matches the classic Chrome Dino look.
        if self.width < MIN_WIDTH || self.height < MIN_HEIGHT {
            // Word-wrapped, both-axes-centered "too small" notice.
            let msg = format!(
                "Terminal too small ({}x{}). Need at least {}x{}.",
                self.width, self.height, MIN_WIDTH, MIN_HEIGHT
            );
            let max_w = (self.width as usize).max(1);
            let lines = word_wrap(&msg, max_w);
            let n = lines.len() as u16;
            let start_y = self.height.saturating_sub(n) / 2;
            queue!(
                stdout,
                ResetColor,
                SetBackgroundColor(Color::White),
                SetForegroundColor(Color::Black),
                Clear(ClearType::All),
            )?;
            for (i, line) in lines.iter().enumerate() {
                let lw = line.chars().count() as u16;
                let x = self.width.saturating_sub(lw) / 2;
                queue!(stdout, MoveTo(x, start_y + i as u16), Print(line))?;
            }
            queue!(stdout, ResetColor)?;
            stdout.flush()?;
            return Ok(());
        }

        queue!(
            stdout,
            SetBackgroundColor(Color::White),
            SetForegroundColor(Color::Black),
            Clear(ClearType::All),
        )?;

        // ── Clouds (DarkGrey on white = clearly visible but not loud)
        queue!(stdout, SetForegroundColor(Color::DarkGrey))?;
        for c in &self.clouds {
            let sprite = c.sprite();
            let h = c.height();
            if c.y + h >= self.ground_y {
                continue;
            }
            let cx = c.x as i32;
            for (i, line) in sprite.iter().enumerate() {
                let chars: Vec<char> = line.chars().collect();
                let lw = chars.len() as i32;
                if cx + lw <= 0 || cx >= self.width as i32 {
                    continue;
                }
                let (start, draw_x) = if cx < 0 {
                    ((-cx) as usize, 0u16)
                } else {
                    (0usize, cx as u16)
                };
                let end = if cx + lw > self.width as i32 {
                    (self.width as i32 - cx) as usize
                } else {
                    chars.len()
                };
                if start >= end {
                    continue;
                }
                let s: String = chars[start..end].iter().collect();
                queue!(stdout, MoveTo(draw_x, c.y + i as u16), Print(s))?;
            }
        }

        // ── Ground line (black, bold)
        let mut ground = String::with_capacity(self.width as usize * 3);
        for _ in 0..self.width {
            ground.push('─');
        }
        queue!(
            stdout,
            SetAttribute(Attribute::Bold),
            SetForegroundColor(Color::Black),
            MoveTo(0, self.ground_y),
            Print(&ground),
            SetAttribute(Attribute::NormalIntensity),
        )?;

        // ── Ground texture (sparse pebbles, scrolls with world speed)
        queue!(stdout, SetForegroundColor(Color::DarkGrey))?;
        let scroll = (self.elapsed * self.speed) as i32;
        for i in 0..self.width as i32 {
            let v = (i + scroll).rem_euclid(19);
            if v == 0 {
                queue!(stdout, MoveTo(i as u16, self.ground_y + 1), Print("·"))?;
            } else if v == 7 {
                queue!(stdout, MoveTo(i as u16, self.ground_y + 1), Print("."))?;
            }
        }

        // ── Obstacles (cacti = dark green, low birds = dark blue, high
        //    birds = dark magenta). Birds visually bob up/down on a sine
        //    wave; the offset is RENDER-ONLY — collision still uses the
        //    nominal top_y so gameplay rules stay deterministic.
        for o in &self.obstacles {
            let color = match o.kind {
                ObstacleKind::CactusSmall | ObstacleKind::CactusLarge => Color::DarkGreen,
                ObstacleKind::BirdLow => Color::DarkBlue,
                ObstacleKind::BirdHigh => Color::DarkMagenta,
            };
            queue!(stdout, SetForegroundColor(color))?;
            let sprite = o.sprite_at(self.elapsed);
            let nominal_oy = o.top_y(self.ground_y) as i32;
            let render_oy = match o.kind {
                ObstacleKind::BirdLow | ObstacleKind::BirdHigh => {
                    // Period ~1.2 s, amplitude 1 cell — visible flutter,
                    // small enough that it doesn't suggest the hitbox moved.
                    let phase = self.elapsed * std::f32::consts::TAU / 1.2 + o.bob_phase;
                    nominal_oy + phase.sin().round() as i32
                }
                _ => nominal_oy,
            };
            let oy = render_oy.max(0) as u16;
            let ox = o.x as i32;
            let ow = o.width() as i32;
            for (i, line) in sprite.iter().enumerate() {
                let row = oy + i as u16;
                if row >= self.ground_y {
                    continue;
                }
                if ox >= 0 && ox + ow <= self.width as i32 {
                    queue!(stdout, MoveTo(ox as u16, row), Print(line))?;
                } else if ox < 0 {
                    let skip = (-ox) as usize;
                    let chars: Vec<char> = line.chars().collect();
                    if skip < chars.len() {
                        let s: String = chars[skip..].iter().collect();
                        queue!(stdout, MoveTo(0, row), Print(s))?;
                    }
                } else if ox < self.width as i32 {
                    let take = (self.width as i32 - ox) as usize;
                    let chars: Vec<char> = line.chars().collect();
                    let s: String = chars.iter().take(take).collect();
                    queue!(stdout, MoveTo(ox as u16, row), Print(s))?;
                }
            }
        }

        // ── Dino (black + bold = maximum contrast on white)
        let sprite = self.dino_sprite();
        let color = if self.game_over {
            Color::DarkRed
        } else {
            Color::Black
        };
        queue!(
            stdout,
            SetAttribute(Attribute::Bold),
            SetForegroundColor(color),
        )?;
        let dy = self.dino_y as u16;
        for (i, line) in sprite.iter().enumerate() {
            queue!(stdout, MoveTo(DINO_X, dy + i as u16), Print(line))?;
        }
        queue!(stdout, SetAttribute(Attribute::NormalIntensity))?;

        // ── HUD on the right side.
        //   Row 0:  current run score (left), HI in the corner (right, bold).
        //           The current score itself goes bold while it's beating HI.
        //   Row 1:  LAST <score> — the most recent finished run.
        //   Row 2+: older runs, newest-first, plain weight.
        // Everything right-aligns to the same rightmost column so the
        // numbers stack neatly underneath each other.
        let cur = self.score as u32;
        let hi_label = format!("HI {:05}", self.high_score);
        let cur_str = format!("{:05}", cur);
        let right_pad: u16 = 1;
        let hi_x = self
            .width
            .saturating_sub(hi_label.chars().count() as u16 + right_pad);
        // Three-space gap separates current score from HI for breathing room.
        let cur_x = hi_x.saturating_sub(cur_str.chars().count() as u16 + 3);
        let beating_record = cur > self.high_score && cur > 0;

        queue!(
            stdout,
            // HI label in the corner.
            SetAttribute(Attribute::Bold),
            SetForegroundColor(Color::Black),
            MoveTo(hi_x, 0),
            Print(&hi_label),
            // Current score — bold only when actively beating HI.
            SetAttribute(if beating_record {
                Attribute::Bold
            } else {
                Attribute::NormalIntensity
            }),
            SetForegroundColor(if beating_record {
                Color::DarkRed
            } else {
                Color::Black
            }),
            MoveTo(cur_x, 0),
            Print(&cur_str),
            SetAttribute(Attribute::NormalIntensity),
        )?;

        // Score values right-align to the same column as HI's last digit.
        // For "HI 04567" (8 chars) starting at hi_x, the score's last char
        // is at hi_x + 7. We anchor LAST and history entries to that column.
        let score_right = hi_x + hi_label.chars().count() as u16 - 1;
        let score_width: u16 = 5;
        let score_left = score_right + 1 - score_width;

        if let Some(&last) = self.recent_scores.first() {
            let last_label = format!("LAST {:05}", last);
            let last_x = score_right + 1 - last_label.chars().count() as u16;
            queue!(
                stdout,
                SetAttribute(Attribute::Bold),
                SetForegroundColor(Color::DarkGrey),
                MoveTo(last_x, 1),
                Print(last_label),
                SetAttribute(Attribute::NormalIntensity),
            )?;
        }

        // Older runs underneath, plain weight, right-aligned to score column.
        for (i, &s) in self
            .recent_scores
            .iter()
            .skip(1)
            .take(HISTORY_MAX - 1)
            .enumerate()
        {
            let row = 2 + i as u16;
            if row >= self.ground_y {
                break;
            }
            queue!(
                stdout,
                SetForegroundColor(Color::DarkGrey),
                MoveTo(score_left, row),
                Print(format!("{:05}", s)),
            )?;
        }

        // ── Title screen — only shown on the first launch (Game::new with
        //    start_running == false). Layout: banner + "Press SPACE" +
        //    difficulty selector + controls hint, vertically centered above
        //    the ground.
        if !self.started {
            let banner_h = TITLE_ART.len() as u16;
            let banner_w = TITLE_ART[0].chars().count() as u16;
            let press = "Press SPACE to start";
            let controls = "SPACE/↑ jump   ↓ duck   ← → difficulty   Q quit";
            let block_h = banner_h + 6; // banner + 3 gaps + 3 single-line rows
            let start_y = self.ground_y.saturating_sub(block_h) / 2;
            let bx = self.width.saturating_sub(banner_w) / 2;
            queue!(
                stdout,
                SetAttribute(Attribute::Bold),
                SetForegroundColor(Color::DarkRed),
            )?;
            for (i, line) in TITLE_ART.iter().enumerate() {
                queue!(stdout, MoveTo(bx, start_y + i as u16), Print(line))?;
            }
            let press_y = start_y + banner_h + 1;
            queue!(
                stdout,
                SetForegroundColor(Color::Black),
                MoveTo(self.width.saturating_sub(press.len() as u16) / 2, press_y),
                Print(press),
                SetAttribute(Attribute::NormalIntensity),
            )?;
            self.render_difficulty_selector(stdout, press_y + 2)?;
            queue!(
                stdout,
                SetForegroundColor(Color::DarkGrey),
                MoveTo(
                    self.width.saturating_sub(controls.chars().count() as u16) / 2,
                    press_y + 4,
                ),
                Print(controls),
            )?;
        }

        // ── Game-over screen — no difficulty selector (locked after first
        //    start, otherwise the high score would be meaningless). SPACE
        //    restarts immediately.
        if self.game_over {
            let banner_h = GAME_OVER_ART.len() as u16;
            let banner_w = GAME_OVER_ART[0].chars().count() as u16;
            let hint = "SPACE restart   Q quit";
            let block_h = banner_h + 2; // banner + gap + hint
            let start_y = self.ground_y.saturating_sub(block_h) / 2;
            let bx = self.width.saturating_sub(banner_w) / 2;
            queue!(
                stdout,
                SetAttribute(Attribute::Bold),
                SetForegroundColor(Color::DarkRed),
            )?;
            for (i, line) in GAME_OVER_ART.iter().enumerate() {
                queue!(stdout, MoveTo(bx, start_y + i as u16), Print(line))?;
            }
            queue!(
                stdout,
                SetForegroundColor(Color::Black),
                MoveTo(
                    self.width.saturating_sub(hint.chars().count() as u16) / 2,
                    start_y + banner_h + 1,
                ),
                Print(hint),
                SetAttribute(Attribute::NormalIntensity),
            )?;
        }

        queue!(stdout, ResetColor, MoveTo(0, 0))?;
        stdout.flush()?;
        Ok(())
    }

    fn render_difficulty_selector<W: Write>(&self, stdout: &mut W, y: u16) -> io::Result<()> {
        const SEPARATOR: &str = "   ";
        const ARROW_L: &str = "←  ";
        const ARROW_R: &str = "  →";
        let selected = self.selected_difficulty.index();

        // Slot width per label = label.len() + 4 (either "[ X ]" or "  X  ").
        let mut total: usize = ARROW_L.chars().count() + ARROW_R.chars().count();
        for d in Difficulty::ALL {
            total += d.label().len() + 4;
        }
        total += SEPARATOR.chars().count() * (Difficulty::ALL.len() - 1);

        let start_x = self.width.saturating_sub(total as u16) / 2;
        queue!(
            stdout,
            MoveTo(start_x, y),
            SetAttribute(Attribute::Bold),
            SetForegroundColor(Color::DarkRed),
            Print(ARROW_L),
        )?;

        for (i, d) in Difficulty::ALL.iter().enumerate() {
            if i > 0 {
                queue!(
                    stdout,
                    SetAttribute(Attribute::NormalIntensity),
                    SetForegroundColor(Color::DarkGrey),
                    Print(SEPARATOR),
                )?;
            }
            if i == selected {
                queue!(
                    stdout,
                    SetAttribute(Attribute::Bold),
                    SetForegroundColor(Color::DarkRed),
                    Print(format!("[ {} ]", d.label())),
                )?;
            } else {
                queue!(
                    stdout,
                    SetAttribute(Attribute::NormalIntensity),
                    SetForegroundColor(Color::DarkGrey),
                    Print(format!("  {}  ", d.label())),
                )?;
            }
        }

        queue!(
            stdout,
            SetAttribute(Attribute::Bold),
            SetForegroundColor(Color::DarkRed),
            Print(ARROW_R),
            SetAttribute(Attribute::NormalIntensity),
        )?;
        Ok(())
    }
}

fn main() -> io::Result<()> {
    let initial_difficulty = match parse_args() {
        Ok(d) => d,
        Err(code) => std::process::exit(code),
    };

    let mut stdout = io::stdout();
    enable_raw_mode()?;
    execute!(stdout, EnterAlternateScreen, Hide)?;

    let result = run(&mut stdout, initial_difficulty);

    let _ = execute!(stdout, Show, ResetColor, LeaveAlternateScreen);
    let _ = disable_raw_mode();

    result
}

fn parse_args() -> Result<Difficulty, i32> {
    let mut iter = std::env::args().skip(1);
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print_help();
                return Err(0);
            }
            "-d" | "--difficulty" => match iter.next() {
                Some(val) => match Difficulty::from_arg(&val) {
                    Some(d) => return Ok(d),
                    None => {
                        eprintln!("Unknown difficulty: {val}");
                        eprintln!("Expected: relaxed | standard | brutal");
                        return Err(2);
                    }
                },
                None => {
                    eprintln!("--difficulty needs a value (relaxed|standard|brutal)");
                    return Err(2);
                }
            },
            other => {
                if let Some(d) = Difficulty::from_arg(other) {
                    return Ok(d);
                }
                eprintln!("Unknown argument: {other}");
                eprintln!("Try --help.");
                return Err(2);
            }
        }
    }
    Ok(Difficulty::Standard)
}

fn print_help() {
    println!("TTY-Rex — Rust + crossterm tribute to Chrome's T-Rex runner");
    println!();
    println!("USAGE:");
    println!("    tty-rex [DIFFICULTY]");
    println!("    tty-rex --difficulty <relaxed|standard|brutal>");
    println!("    tty-rex -d brutal");
    println!();
    println!("DIFFICULTY:");
    println!("    relaxed    gentle jump, low speed");
    println!("    standard   balanced (default)");
    println!("    brutal     fast, heavy gravity");
    println!();
    println!("CONTROLS:");
    println!("    SPACE / ↑    jump");
    println!("    ↓            duck");
    println!("    ← →          change difficulty (title screen only)");
    println!("    Q / Esc      quit");
    println!();
    println!("The difficulty is locked once the first game starts so the");
    println!("high score remains comparable across rounds in the same session.");
}

// Greedy word-wrap. Words longer than `max_width` are emitted on their own
// line and may still overflow the column — better than splitting a glyph.
fn word_wrap(text: &str, max_width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let cw = current.chars().count();
        let w = word.chars().count();
        if cw == 0 {
            current.push_str(word);
        } else if cw + 1 + w <= max_width {
            current.push(' ');
            current.push_str(word);
        } else {
            lines.push(std::mem::take(&mut current));
            current.push_str(word);
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

fn run<W: Write>(stdout: &mut W, initial_difficulty: Difficulty) -> io::Result<()> {
    let (w0, h0) = terminal::size()?;
    let mut high_score = 0u32;
    let difficulty = initial_difficulty;
    // The title screen is shown only on the very first iteration; every
    // subsequent restart skips straight back into gameplay.
    let mut show_title = true;
    // Session-persistent run history. Each finished round prepends its
    // score; capped to HISTORY_MAX entries inside Game::update.
    let mut recent_scores: Vec<u32> = Vec::new();

    'session: loop {
        let mut game = Game::new(
            w0,
            h0,
            high_score,
            difficulty,
            !show_title,
            std::mem::take(&mut recent_scores),
        );
        show_title = false;
        let (w, h) = terminal::size()?;
        game.width = w;
        game.height = h;
        game.ground_y = h.saturating_sub(GROUND_OFFSET);
        game.dino_y = (game.ground_y as f32) - (DINO_HEIGHT as f32);

        let mut last = Instant::now();

        loop {
            let frame_start = Instant::now();
            let dt = (frame_start - last).as_secs_f32().min(0.05);
            last = frame_start;

            while event::poll(Duration::ZERO)? {
                match event::read()? {
                    Event::Key(KeyEvent {
                        code,
                        modifiers,
                        kind,
                        ..
                    }) if matches!(kind, KeyEventKind::Press | KeyEventKind::Repeat) => {
                        if modifiers.contains(KeyModifiers::CONTROL)
                            && matches!(code, KeyCode::Char('c') | KeyCode::Char('C'))
                        {
                            return Ok(());
                        }
                        match code {
                            KeyCode::Char('q') | KeyCode::Char('Q') | KeyCode::Esc => return Ok(()),
                            KeyCode::Char(' ')
                            | KeyCode::Up
                            | KeyCode::Char('w')
                            | KeyCode::Char('W') => {
                                if game.game_over {
                                    // SPACE on game-over = immediate restart
                                    // at the locked difficulty, no title screen.
                                    high_score = game.high_score;
                                    recent_scores = std::mem::take(&mut game.recent_scores);
                                    continue 'session;
                                }
                                if !game.started {
                                    game.started = true;
                                }
                                game.jump();
                            }
                            KeyCode::Down | KeyCode::Char('s') | KeyCode::Char('S') => {
                                if game.started && !game.game_over {
                                    game.duck();
                                }
                            }
                            KeyCode::Left | KeyCode::Char('a') | KeyCode::Char('A') => {
                                // Difficulty switch is only valid on the
                                // initial title screen; locked thereafter.
                                if !game.started {
                                    let prev = game.selected_difficulty.prev();
                                    game.set_difficulty(prev);
                                }
                            }
                            KeyCode::Right | KeyCode::Char('d') | KeyCode::Char('D') => {
                                if !game.started {
                                    let next = game.selected_difficulty.next();
                                    game.set_difficulty(next);
                                }
                            }
                            KeyCode::Char('r') | KeyCode::Char('R') => {
                                if game.game_over {
                                    high_score = game.high_score;
                                    recent_scores = std::mem::take(&mut game.recent_scores);
                                    continue 'session;
                                }
                            }
                            _ => {}
                        }
                    }
                    Event::Resize(nw, nh) => {
                        game.width = nw;
                        game.height = nh;
                        game.ground_y = nh.saturating_sub(GROUND_OFFSET);
                        let dh = if game.ducking {
                            DUCK_HEIGHT
                        } else {
                            DINO_HEIGHT
                        };
                        let max_y = (game.ground_y as f32) - dh as f32;
                        if game.dino_y > max_y {
                            game.dino_y = max_y;
                        }
                    }
                    _ => {}
                }
            }

            game.update(dt);
            game.render(stdout)?;

            let elapsed = frame_start.elapsed();
            if elapsed < FRAME_DURATION {
                std::thread::sleep(FRAME_DURATION - elapsed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Builds a baseline running-on-the-ground game on an 80x24 field with
    // no clouds or obstacles. Tests then mutate state and push obstacles.
    fn fresh_game() -> Game {
        let mut g = Game::new(80, 24, 0, Difficulty::Standard, true, Vec::new());
        g.clouds.clear();
        g
    }

    fn add_obstacle(g: &mut Game, kind: ObstacleKind, x: f32) {
        g.obstacles.push(Obstacle {
            x,
            kind,
            bob_phase: 0.0,
        });
    }

    fn make_ducking(g: &mut Game) {
        g.ducking = true;
        g.dino_y = (g.ground_y as f32) - DUCK_HEIGHT as f32;
        g.dino_vy = 0.0;
    }

    fn make_jumping(g: &mut Game, height_above_ground_top: f32, vy: f32) {
        // Place dino somewhere mid-air above its running ground_top.
        g.dino_y = (g.ground_y as f32) - DINO_HEIGHT as f32 - height_above_ground_top;
        g.dino_vy = vy;
    }

    #[test]
    fn empty_field_does_not_collide() {
        let g = fresh_game();
        assert!(!g.check_collision());
    }

    #[test]
    fn small_cactus_under_running_dino_collides() {
        let mut g = fresh_game();
        add_obstacle(&mut g, ObstacleKind::CactusSmall, DINO_X as f32);
        assert!(g.check_collision());
    }

    #[test]
    fn large_cactus_under_running_dino_collides() {
        let mut g = fresh_game();
        add_obstacle(&mut g, ObstacleKind::CactusLarge, DINO_X as f32);
        assert!(g.check_collision());
    }

    #[test]
    fn large_cactus_arm_at_dino_right_edge_collides() {
        // Regression: the previous AABB inset excluded the cactus's
        // outermost columns, where its arms live (sprite cols 0 and 4 of
        // row 1). Tight bbox now treats them as solid.
        let mut g = fresh_game();
        // Dino visible body spans cols 6..14. Place cactus so its left
        // arm (sprite col 0) lands at col 13.
        add_obstacle(&mut g, ObstacleKind::CactusLarge, 13.0);
        assert!(g.check_collision());
    }

    #[test]
    fn cactus_well_to_the_right_does_not_collide() {
        let mut g = fresh_game();
        add_obstacle(&mut g, ObstacleKind::CactusSmall, 30.0);
        assert!(!g.check_collision());
    }

    #[test]
    fn cactus_already_passed_left_does_not_collide() {
        let mut g = fresh_game();
        add_obstacle(&mut g, ObstacleKind::CactusSmall, -10.0);
        assert!(!g.check_collision());
    }

    #[test]
    fn ducking_dino_clears_low_bird() {
        let mut g = fresh_game();
        make_ducking(&mut g);
        add_obstacle(&mut g, ObstacleKind::BirdLow, DINO_X as f32);
        assert!(!g.check_collision(), "ducking must dodge low bird");
    }

    #[test]
    fn running_dino_collides_with_low_bird() {
        let mut g = fresh_game();
        add_obstacle(&mut g, ObstacleKind::BirdLow, DINO_X as f32);
        assert!(g.check_collision());
    }

    #[test]
    fn running_dino_passes_under_high_bird() {
        let mut g = fresh_game();
        add_obstacle(&mut g, ObstacleKind::BirdHigh, DINO_X as f32);
        assert!(!g.check_collision(), "running dino must clear high bird");
    }

    #[test]
    fn ducking_dino_passes_under_high_bird() {
        let mut g = fresh_game();
        make_ducking(&mut g);
        add_obstacle(&mut g, ObstacleKind::BirdHigh, DINO_X as f32);
        assert!(!g.check_collision());
    }

    #[test]
    fn jumping_dino_collides_with_high_bird() {
        let mut g = fresh_game();
        // Mid-jump: body lifted ~3 cells off the running ground_top.
        make_jumping(&mut g, 3.0, -10.0);
        add_obstacle(&mut g, ObstacleKind::BirdHigh, DINO_X as f32);
        assert!(g.check_collision(), "jumping into high bird must hit");
    }

    #[test]
    fn ducking_does_not_save_against_small_cactus() {
        let mut g = fresh_game();
        make_ducking(&mut g);
        add_obstacle(&mut g, ObstacleKind::CactusSmall, DINO_X as f32);
        assert!(g.check_collision());
    }

    #[test]
    fn ducking_does_not_save_against_large_cactus() {
        let mut g = fresh_game();
        make_ducking(&mut g);
        add_obstacle(&mut g, ObstacleKind::CactusLarge, DINO_X as f32);
        assert!(g.check_collision());
    }

    #[test]
    fn tight_bbox_skips_empty_top_row_of_duck_sprite() {
        // The duck sprite has a deliberately empty first row used as
        // padding. Tight bbox must report y_min = 1, not 0.
        let (_, _, y_min, _) = tight_bbox(&DUCK_RUN_A);
        assert_eq!(y_min, 1, "duck sprite's empty top row must be skipped");
    }

    #[test]
    fn tight_bbox_returns_full_extent_for_large_cactus() {
        // Large cactus has visible cells on every column (row 1 is
        // "█▄█▄█") and on every row, so the tight bbox equals the full
        // sprite extent.
        let (x0, x1, y0, y1) = tight_bbox(&CACTUS_L);
        assert_eq!((x0, x1, y0, y1), (0, 5, 0, 4));
    }

    #[test]
    fn tight_bbox_insets_small_cactus_to_inner_cross() {
        // Small cactus only touches columns 1..4 (and only those).
        let (x0, x1, _, _) = tight_bbox(&CACTUS_S);
        assert_eq!((x0, x1), (1, 4));
    }
}
