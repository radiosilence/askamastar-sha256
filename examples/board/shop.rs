//! The workshop: its repairs, in order, and how one is put somewhere else.

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::{RwLock, watch};

#[derive(Clone)]
pub struct Repair {
    pub id: u32,
    pub bike: String,
    pub work: String,
    pub stage: Stage,
    /// How many times somebody has put it somewhere, the same place included. A page that draws it is sent the card
    /// after every move, so one that showed the move early finds out how it ended.
    pub moves: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Booked,
    Stand,
    Ready,
}

impl Stage {
    pub const ALL: [Self; 3] = [Self::Booked, Self::Stand, Self::Ready];

    pub fn name(self) -> &'static str {
        match self {
            Self::Booked => "Booked in",
            Self::Stand => "On the stand",
            Self::Ready => "Ready to collect",
        }
    }

    pub fn before(self) -> Option<Self> {
        match self {
            Self::Booked => None,
            Self::Stand => Some(Self::Booked),
            Self::Ready => Some(Self::Stand),
        }
    }

    pub fn after(self) -> Option<Self> {
        match self {
            Self::Booked => Some(Self::Stand),
            Self::Stand => Some(Self::Ready),
            Self::Ready => None,
        }
    }
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Booked => "booked",
            Self::Stand => "stand",
            Self::Ready => "ready",
        })
    }
}

/// Somewhere in a column: before a repair, or at the end. A form says it as `stand-7` or `stand`.
///
/// It names the repair that comes after and not a position, which would be another place once somebody else had moved
/// something.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Place {
    pub stage: Stage,
    pub before: Option<u32>,
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.stage.fmt(f)?;
        self.before.map_or(Ok(()), |id| write!(f, "-{id}"))
    }
}

impl From<Place> for String {
    fn from(place: Place) -> Self {
        place.to_string()
    }
}

impl FromStr for Place {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (stage, before) = match text.split_once('-') {
            Some((stage, id)) => (stage, Some(id.parse().map_err(|_| "not a repair")?)),
            None => (text, None),
        };
        let stage = Stage::ALL.into_iter().find(|s| s.to_string() == stage);
        Ok(Self {
            stage: stage.ok_or("not a column")?,
            before,
        })
    }
}

impl TryFrom<String> for Place {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

/// The repairs, and word of every change to them.
#[derive(Clone, Default)]
pub struct Shop {
    all: Arc<RwLock<All>>,
    changed: watch::Sender<()>,
}

#[derive(Default)]
struct All {
    /// In every column at once: one column's are those of its stage, in this order.
    repairs: Vec<Repair>,
    added: u32,
}

impl All {
    fn put(&mut self, id: u32, to: Place) {
        let Some(from) = self.repairs.iter().position(|repair| repair.id == id) else {
            return;
        };
        self.repairs[from].moves += 1;
        if to.before == Some(id) {
            return;
        }
        let mut repair = self.repairs.remove(from);
        repair.stage = to.stage;
        // The one it goes before may have been moved to another column since, and the column is what was meant.
        let before = to.before.and_then(|before| {
            let mut all = self.repairs.iter();
            all.position(|repair| repair.id == before && repair.stage == to.stage)
        });
        self.repairs
            .insert(before.unwrap_or(self.repairs.len()), repair);
    }
}

impl Shop {
    pub fn changes(&self) -> watch::Receiver<()> {
        self.changed.subscribe()
    }

    async fn change<T>(&self, change: impl FnOnce(&mut All) -> T) -> T {
        let changed = change(&mut *self.all.write().await);
        self.changed.send_replace(());
        changed
    }

    pub async fn matching(&self, q: &str) -> Vec<Repair> {
        let q = q.to_lowercase();
        let all = self.all.read().await;
        let found = all.repairs.iter().filter(|repair| {
            let mut said = [&repair.bike, &repair.work].into_iter();
            said.any(|text| text.to_lowercase().contains(&q))
        });
        found.cloned().collect()
    }

    pub async fn add(&self, bike: &str, work: &str) -> u32 {
        self.change(|all| {
            all.added += 1;
            all.repairs.push(Repair {
                id: all.added,
                bike: bike.to_owned(),
                work: work.to_owned(),
                stage: Stage::Booked,
                moves: 0,
            });
            all.added
        })
        .await
    }

    /// Whoever is last to move it has it where they put it.
    pub async fn put(&self, id: u32, to: Place) {
        self.change(|all| all.put(id, to)).await;
    }

    pub async fn remove(&self, id: u32) {
        self.change(|all| all.repairs.retain(|repair| repair.id != id))
            .await;
    }

    /// This many to start with.
    pub async fn sample(repairs: usize) -> Self {
        let bikes = [
            ("Brompton M6L", "Rear hub slips out of third"),
            ("Dawes Galaxy", "New bottom bracket"),
            ("Trek FX 2", "Front wheel out of true"),
            ("Pashley Princess", "Replace both tyres"),
            ("Genesis Croix de Fer", "Bleed hydraulic brakes"),
            ("Raleigh Twenty", "Seized seat post"),
            ("Specialized Allez", "Chain, cassette and cables"),
            ("Tern GSD", "Motor cuts out on hills"),
            ("Surly Long Haul Trucker", "Broken spoke, drive side"),
            ("Kona Jake", "Headset is loose"),
        ];
        let shop = Self::default();
        for ((bike, work), n) in bikes.iter().cycle().zip(0..repairs) {
            let id = shop.add(bike, work).await;
            let stage = [Stage::Booked, Stage::Stand, Stage::Booked, Stage::Ready][n % 4];
            shop.put(
                id,
                Place {
                    stage,
                    before: None,
                },
            )
            .await;
        }
        shop
    }
}
