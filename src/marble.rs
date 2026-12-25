//! The machine that the example diagram controls: a marble on a plate that two motors tilt. A camera
//! above it reports where the marble is.

use crate::generate::Dice;

const GRAVITY: f64 = 9.81; // m/s^2
/// A solid ball puts 2/7 of the push into spinning, so 5/7 is left for rolling along.
const ROLLING_SHARE: f64 = 5.0 / 7.0;
const DRAG: f64 = 0.15; // 1/s
const MOTOR_LAG: f64 = 0.04; // s
const MOTOR_SPEED: f64 = 3.0; // rad/s
const LARGEST_TILT: f64 = 0.21; // rad
pub const PLATE: f64 = 0.25; // m from the middle to the edge
const FRAME_TICKS: u64 = 8;
pub const TICK: f64 = 1.0 / 480.0; // s

#[derive(Clone, Copy, Debug, Default)]
struct Axis {
    position: f64,
    speed: f64,
    tilt: f64,
    photo: f64, // where the camera last saw the marble, and the frame that is on its way
    next_photo: f64,
}

/// Both directions behave the same way and do not disturb each other.
#[derive(Clone, Debug)]
pub struct Marble {
    axes: [Axis; 2],
    noise: f64, // m
    dice: Dice,
    tick: u64,
}

impl Marble {
    pub fn at(position: [f64; 2], noise: f64, seed: u64) -> Marble {
        let axes = position.map(|position| Axis {
            position,
            photo: position,
            next_photo: position,
            ..Axis::default()
        });
        Marble { axes, noise, dice: Dice::new(seed), tick: 0 }
    }

    pub fn position(&self) -> [f64; 2] {
        self.axes.map(|axis| axis.position)
    }

    pub fn tilt(&self) -> [f64; 2] {
        self.axes.map(|axis| axis.tilt)
    }

    pub fn photo(&self) -> [f64; 2] {
        self.axes.map(|axis| axis.photo)
    }

    pub fn is_on_plate(&self) -> bool {
        self.axes.iter().all(|axis| axis.position.abs() <= PLATE)
    }

    pub fn flick(&mut self, speed: [f64; 2]) {
        self.axes.iter_mut().zip(speed).for_each(|(axis, speed)| axis.speed += speed);
    }

    pub fn step(&mut self, wanted: [f64; 2]) {
        let new_frame = self.tick.is_multiple_of(FRAME_TICKS);
        for (axis, wanted) in self.axes.iter_mut().zip(wanted) {
            if new_frame {
                axis.photo = axis.next_photo;
                let noise = self.noise * self.dice.between(-1.0, 1.0);
                axis.next_photo = axis.position + noise;
            }
            let wanted = if wanted.is_finite() { wanted } else { 0.0 };
            let wanted = wanted.clamp(-LARGEST_TILT, LARGEST_TILT);
            let turning = ((wanted - axis.tilt) / MOTOR_LAG).clamp(-MOTOR_SPEED, MOTOR_SPEED);
            axis.tilt += turning * TICK;
            axis.speed += (ROLLING_SHARE * GRAVITY * axis.tilt.sin() - DRAG * axis.speed) * TICK;
            axis.position += axis.speed * TICK;
        }
        self.tick += 1;
    }
}
