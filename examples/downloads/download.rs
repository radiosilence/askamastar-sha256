//! One download.

use askamastar::{Address as _, Changes, Page, view, watch};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Result;

use super::jobs::{self, Format, Job};
use super::{Act, Choose, Download, Downloads, Jobs, Layout, Remove, What};

#[view("downloads/download.html")]
pub struct Detail {
    layout: Layout,
    job: Job,
}

impl Page for Download {
    type Cx = State<Jobs>;
    type View = Detail;

    async fn load(&self, jobs: &State<Jobs>) -> Result<Detail> {
        Ok(Detail {
            layout: Layout::of(jobs).await,
            job: jobs.get(self.id).await.ok_or(StatusCode::NOT_FOUND)?,
        })
    }

    fn changes(&self, jobs: &State<Jobs>) -> Option<Changes> {
        Some(watch(jobs.changes()))
    }
}
