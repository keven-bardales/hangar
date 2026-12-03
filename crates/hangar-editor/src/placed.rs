//! A canvas cache per place on screen. iced_wgpu keeps one GPU upload per cache, so a cache
//! drawn at two places in one frame is prepared twice through one text renderer, and wgpu
//! then refuses the frame ("StagingBelt staging buffer is still mapped") and closes the
//! window. That happens when one editor or diff shows in two panes at once, as "Abrir al
//! lado" allows. Each place gets a cache of its own instead.

use std::cell::{Cell, RefCell};

use iced::widget::canvas::{Cache, Frame, Geometry};
use iced::{Rectangle, Renderer};

/// The places kept; the one drawn longest ago goes first. Two panes and a preview fit.
const PLACES: usize = 4;

/// Where a canvas sits, to the pixel.
type Place = (i32, i32);

#[derive(Default)]
pub struct PlacedCache {
    caches: RefCell<Vec<(Place, Cache, u64)>>,
    clock: Cell<u64>,
}

impl PlacedCache {
    /// Draws through the cache kept for `bounds`'s place, as [`Cache::draw`] does.
    pub fn draw(
        &self,
        renderer: &Renderer,
        bounds: Rectangle,
        paint: impl FnOnce(&mut Frame),
    ) -> Geometry {
        let slot = self.slot(place(bounds));
        let caches = self.caches.borrow();
        caches[slot].1.draw(renderer, bounds.size(), paint)
    }

    /// Forgets every drawing, as [`Cache::clear`] does.
    pub fn clear(&self) {
        self.caches.borrow().iter().for_each(|(_, cache, _)| cache.clear());
    }

    /// The index of the cache for `at`, made when new, the oldest dropped past [`PLACES`].
    fn slot(&self, at: Place) -> usize {
        let now = self.clock.get() + 1;
        self.clock.set(now);
        let mut caches = self.caches.borrow_mut();
        if let Some(i) = caches.iter().position(|(p, _, _)| *p == at) {
            caches[i].2 = now;
            return i;
        }
        if caches.len() >= PLACES
            && let Some(oldest) =
                caches.iter().enumerate().min_by_key(|(_, (_, _, t))| *t).map(|(i, _)| i)
        {
            caches.remove(oldest);
        }
        caches.push((at, Cache::new(), now));
        caches.len() - 1
    }

    #[cfg(test)]
    fn places(&self) -> Vec<Place> {
        self.caches.borrow().iter().map(|(p, _, _)| *p).collect()
    }
}

fn place(bounds: Rectangle) -> Place {
    (bounds.x.round() as i32, bounds.y.round() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_places_in_one_frame_get_two_caches_and_old_places_are_dropped() {
        let cache = PlacedCache::default();
        let left = cache.slot((0, 40));
        let right = cache.slot((700, 40));
        assert_ne!(left, right, "one editor in two panes draws through two caches");
        assert_eq!(cache.slot((0, 40)), left, "a place keeps its cache between frames");
        for x in 1..=4 {
            cache.slot((x * 10, 0));
        }
        assert_eq!(cache.places().len(), PLACES);
        assert!(!cache.places().contains(&(0, 40)), "the place drawn longest ago went first");
        assert!(cache.places().contains(&(40, 0)));
    }
}
