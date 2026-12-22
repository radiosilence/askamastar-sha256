//! The list: what needs an answer, what is under way, and what is done with.

use askamastar::{Address as _, Changes, Page, view, watch};
use axum::extract::State;
use axum::response::Result;

use super::jobs::{self, Format, Job, Problem};
use super::{Act, Add, Choose, Download, Downloads, Jobs, Layout, What};

const PAGE: usize = 8;

#[view("downloads/list.html")]
pub struct List {
    layout: Layout,
    at: Downloads,
    problem: Option<Problem>,
    attention: Vec<Job>,
    under_way: Vec<Job>,
    settled: Vec<Job>,
    more: bool,
    /// Some are settled, whether or not the search finds them.
    any_settled: bool,
}

impl Page for Downloads {
    type Cx = State<Jobs>;
    type View = List;

    async fn load(&self, jobs: &State<Jobs>) -> Result<List> {
        let (mut attention, mut under_way, mut settled) = (Vec::new(), Vec::new(), Vec::new());
        for job in jobs.all().await {
            match job.state {
                jobs::State::Choosing | jobs::State::Failed => attention.push(job),
                jobs::State::Waiting | jobs::State::Running => under_way.push(job),
                jobs::State::Cancelled | jobs::State::Done => settled.push(job),
            }
        }
        let any_settled = !settled.is_empty();
        let q = self.q.trim().to_lowercase();
        settled.retain(|job| job.name.to_lowercase().contains(&q));
        settled.reverse();
        let before = self.page.saturating_sub(1).saturating_mul(PAGE);
        Ok(List {
            layout: Layout::of(jobs).await,
            at: self.clone(),
            problem: match self.refused.as_str() {
                "" => None,
                link => jobs.problem(link).await,
            },
            attention,
            under_way,
            more: settled.len() > before.saturating_add(PAGE),
            settled: settled.into_iter().skip(before).take(PAGE).collect(),
            any_settled,
        })
    }

    fn changes(&self, jobs: &State<Jobs>) -> Option<Changes> {
        Some(watch(jobs.changes()))
    }
}
