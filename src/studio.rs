//! What the settings window has done in the background: reading pictures and working out how they turn into each other.
//! One thread, newest wishes first, so a slider that is being dragged never builds up a queue.
use crate::album::{self, Copied};
use crate::pair::{self, Img, Maps, Pics};
use crate::{log, win};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::WindowsAndMessaging::WM_NULL;

type Size = (u32, u32);

pub enum Job {
    /// Take copies of these files for these slots. Several for one slot are layers, or else a picture for each slot.
    Import(Vec<(usize, Vec<PathBuf>)>),
    /// A whole picture, just big enough to cover `Size` whichever part of it is chosen.
    Whole(u64, Size),
    /// Everything for a preview of this size. Also gets the pair ready for the real screens.
    Show(Pics, Size),
    /// Half and half, for a preset.
    Thumb(Pics, Size),
}

pub struct Shown {
    pub pics: Pics,
    pub a: Img,
    pub b: Img,
    pub maps: Maps,
}

pub enum Done {
    Imported(Vec<(usize, PathBuf, Result<Copied>)>),
    /// With the size of our copy, which tells whether there is anything to choose from.
    Whole(u64, Size, Result<(Img, Size)>),
    Shown(Pics, Result<Box<Shown>>),
    Thumb(Pics, Result<Img>),
}

pub struct Studio {
    jobs: Sender<Job>,
    done: Receiver<Done>,
}

impl Studio {
    /// `wake` gets an empty message whenever there is something to take.
    pub fn new(wake: Option<HWND>) -> Self {
        let ((jobs, todo), (out, done)) = (channel(), channel());
        let wake = wake.map(|h| h.0 as usize);
        std::thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let mut list: Vec<Job> = vec![];
            loop {
                if list.is_empty() {
                    let Ok(j) = todo.recv() else { return };
                    list.push(j);
                }
                list.extend(todo.try_iter());
                let first = next(&mut list);
                let j = list.remove(first);
                if out.send(run(j)).is_err() {
                    return;
                }
                if let Some(h) = wake {
                    win::post(HWND(h as _), WM_NULL, 0);
                }
            }
        });
        Self { jobs, done }
    }

    pub fn ask(&self, j: Job) {
        let _ = self.jobs.send(j);
    }

    pub fn take(&self) -> Option<Done> {
        self.done.try_recv().ok()
    }

}

/// What to do first. Of several previews only the last one is still wanted.
fn next(list: &mut Vec<Job>) -> usize {
    if let Some(last) = list.iter().rposition(|j| matches!(j, Job::Show(..))) {
        let mut i = 0;
        list.retain(|j| {
            i += 1;
            i - 1 == last || !matches!(j, Job::Show(..))
        });
    }
    let rank = |j: &Job| match j {
        Job::Import(_) => 0,
        Job::Whole(..) => 1,
        Job::Show(..) => 2,
        Job::Thumb(..) => 3,
    };
    (0..list.len()).min_by_key(|i| rank(&list[*i])).unwrap_or(0)
}

fn run(j: Job) -> Done {
    match j {
        Job::Import(files) => {
            let sizes = album::sizes();
            Done::Imported(files.into_iter().flat_map(|(i, mut all)| {
                if all.len() > 1 && album::are_layers(&all) {
                    all.sort_by(|a, b| win::by_name(&a.to_string_lossy(), &b.to_string_lossy()));
                    let r = album::import_layers(&all, &sizes);
                    return vec![(i, all.remove(0), r)];
                }
                let one = all.len() == 1;
                all.into_iter().take(2).enumerate().map(|(n, p)| {
                    let r = album::import(&p, &sizes);
                    (if one { i } else { n }, p, r)
                }).collect()
            }).collect())
        }
        Job::Whole(id, size) => Done::Whole(id, size, whole(id, size)),
        Job::Show(p, size) => Done::Shown(p, show(&p, size).map(Box::new)),
        Job::Thumb(p, size) => Done::Thumb(p, thumb(&p, size)),
    }
}

fn whole(id: u64, size: Size) -> Result<(Img, Size)> {
    let file = album::file(id);
    let own = pair::size_of(&file)?;
    Ok((pair::load(&file, album::cover(own, &[size]), (0.5, 0.5))?, own))
}

fn alike_in_shape(a: Size, b: Size) -> bool {
    (a.0 as f32 * b.1 as f32 / (a.1 as f32 * b.0 as f32) - 1.0).abs() < 0.02
}

/// What a preview needs, if it was worked out before for a screen of the same shape. Fast enough to wait for.
pub fn at_hand(p: &Pics, screen: Size, view: Size) -> Option<Box<Shown>> {
    let r = album::read(p, screen).ok().filter(|_| alike_in_shape(screen, view))?;
    Some(Box::new(Shown { pics: *p, a: r.a, b: r.b, maps: r.maps }))
}

fn show(p: &Pics, size: Size) -> Result<Shown> {
    let sizes = album::sizes();
    let mut first = None;
    for s in &sizes {
        let r = album::prepare(p, *s)?;
        first.get_or_insert(r.maps);
    }
    let real = first.ok_or(E_FAIL)?;
    // Cut again rather than shrunk, because the preview may have another shape than the screen.
    let (a, b) = (album::cut(p.a, size)?, album::cut(p.b, size)?);
    let maps = if alike_in_shape(sizes[0], size) { real } else { Maps { turn: real.turn, plain: real.plain, why: real.why, ..album::work_out(p, &a, &b) } };
    log!("settings: pictures {} ready, alike {:.2}, {}", p.text(), maps.alike, maps.told(p.turn));
    Ok(Shown { pics: *p, a, b, maps })
}

/// The lock screen on the left, the desktop on the right, parted by a slanted line.
fn thumb(p: &Pics, size: Size) -> Result<Img> {
    let (mut a, b) = (album::cut(p.a, size)?, album::cut(p.b, size)?);
    let (w, h) = (size.0 as f32, size.1 as f32);
    for (i, (x, y)) in a.px.as_chunks_mut::<4>().0.iter_mut().zip(b.px.as_chunks::<4>().0).enumerate() {
        let (px, py) = ((i as u32 % size.0) as f32, (i as u32 / size.0) as f32);
        let d = px - (w * 0.5 + (h * 0.5 - py) * 0.35);
        let share = (d + 0.5).clamp(0.0, 1.0);
        let line = (1.0 - (d.abs() - 0.5).max(0.0)).clamp(0.0, 1.0) * 0.85;
        (0..3).for_each(|c| {
            let v = x[c] as f32 * (1.0 - share) + y[c] as f32 * share;
            x[c] = (v * (1.0 - line) + 255.0 * line).round() as u8;
        });
    }
    Ok(a)
}
