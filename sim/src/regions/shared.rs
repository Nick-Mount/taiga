//! All regions of a world. What becomes of them in a step is worked out elsewhere, and copying all of them for that would make
//! a tick long. So they're shared with that, and one is only copied if it changes meanwhile.

use super::Region;
use std::ops::{Index, IndexMut};
use std::sync::Arc;

#[derive(Clone, Default)]
pub struct Shared(Vec<Arc<Region>>);

impl Shared {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn iter(&self) -> <&Self as IntoIterator>::IntoIter {
        self.into_iter()
    }

    pub fn iter_mut(&mut self) -> impl ExactSizeIterator<Item = &mut Region> {
        self.into_iter()
    }

    /// So many at a time, for several threads.
    pub fn parts(&self, long: usize) -> impl Iterator<Item = impl Iterator<Item = &Region>> {
        self.0.chunks(long).map(|some| some.iter().map(|region| &**region))
    }

    pub fn parts_mut(&mut self, long: usize) -> impl Iterator<Item = impl Iterator<Item = &mut Region>> {
        self.0.chunks_mut(long).map(|some| some.iter_mut().map(Arc::make_mut))
    }

    pub fn get(&self, i: usize) -> Option<&Region> {
        self.0.get(i).map(|region| &**region)
    }

    pub fn get_mut(&mut self, i: usize) -> Option<&mut Region> {
        self.0.get_mut(i).map(Arc::make_mut)
    }

    pub fn push(&mut self, region: Region) {
        self.0.push(Arc::new(region));
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

impl Index<usize> for Shared {
    type Output = Region;

    fn index(&self, i: usize) -> &Region {
        &self.0[i]
    }
}

impl IndexMut<usize> for Shared {
    fn index_mut(&mut self, i: usize) -> &mut Region {
        Arc::make_mut(&mut self.0[i])
    }
}

impl FromIterator<Region> for Shared {
    fn from_iter<T: IntoIterator<Item = Region>>(regions: T) -> Self {
        Self(regions.into_iter().map(Arc::new).collect())
    }
}

impl<'a> IntoIterator for &'a Shared {
    type Item = &'a Region;
    type IntoIter = std::iter::Map<std::slice::Iter<'a, Arc<Region>>, fn(&'a Arc<Region>) -> &'a Region>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter().map(|region| &**region)
    }
}

impl<'a> IntoIterator for &'a mut Shared {
    type Item = &'a mut Region;
    type IntoIter = std::iter::Map<std::slice::IterMut<'a, Arc<Region>>, fn(&'a mut Arc<Region>) -> &'a mut Region>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter_mut().map(Arc::make_mut)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::regions::Layer;

    #[test]
    fn only_what_changes_while_it_is_shared_is_copied() {
        let mut all: Shared = (0..3).map(|_| Region::none(Layer::Land)).collect();
        let before = all.clone();
        all[1].size = 7;
        assert_eq!((all[1].size, before[1].size), (7, 0));
        let is_same = |i: usize| std::ptr::eq(&all[i], &before[i]);
        assert_eq!([0, 1, 2].map(is_same), [true, false, true]);
    }
}
