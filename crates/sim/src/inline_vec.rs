//! A short list kept in place: up to `N` values with no allocation of its
//! own, so a component that holds one keeps it in the same table row (a
//! processor's charges and the items it is waiting to eject). Derefs to a
//! slice of the values in use.

/// A value to fill the unused places of an [`InlineVec`] with.
pub trait Blank: Copy {
    const BLANK: Self;
}

impl Blank for u8 {
    const BLANK: u8 = 0;
}

impl Blank for u32 {
    const BLANK: u32 = 0;
}

/// Up to `N` copyable values, in place.
#[derive(Clone, Copy)]
pub struct InlineVec<T: Blank, const N: usize> {
    len: u8,
    items: [T; N],
}

impl<T: Blank, const N: usize> InlineVec<T, N> {
    pub const fn new() -> Self {
        assert!(N <= u8::MAX as usize, "too long to keep in place");
        InlineVec {
            len: 0,
            items: [T::BLANK; N],
        }
    }

    /// Appends `value`; panics when all `N` places are taken.
    #[inline]
    pub fn push(&mut self, value: T) {
        assert!((self.len as usize) < N, "an inline list holds {N} at most");
        self.items[self.len as usize] = value;
        self.len += 1;
    }

    /// Removes the value at `index`, moving the ones after it down.
    pub fn remove(&mut self, index: usize) -> T {
        let value = self[index];
        let len = self.len as usize;
        self.items.copy_within(index + 1..len, index);
        self.len -= 1;
        value
    }

    #[inline]
    pub fn clear(&mut self) {
        self.len = 0;
    }
}

impl<T: Blank, const N: usize> Default for InlineVec<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Blank, const N: usize> std::ops::Deref for InlineVec<T, N> {
    type Target = [T];

    #[inline]
    fn deref(&self) -> &[T] {
        &self.items[..self.len as usize]
    }
}

impl<T: Blank, const N: usize> std::ops::DerefMut for InlineVec<T, N> {
    #[inline]
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.items[..self.len as usize]
    }
}

impl<T: Blank + PartialEq, const N: usize> PartialEq for InlineVec<T, N> {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl<T: Blank + std::fmt::Debug, const N: usize> std::fmt::Debug for InlineVec<T, N> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<T: Blank, const N: usize> Extend<T> for InlineVec<T, N> {
    fn extend<I: IntoIterator<Item = T>>(&mut self, iter: I) {
        for value in iter {
            self.push(value);
        }
    }
}

impl<T: Blank, const N: usize> FromIterator<T> for InlineVec<T, N> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        let mut out = Self::new();
        out.extend(iter);
        out
    }
}

impl<T: Blank, const N: usize> IntoIterator for InlineVec<T, N> {
    type Item = T;
    type IntoIter = IntoIter<T, N>;

    fn into_iter(self) -> IntoIter<T, N> {
        IntoIter {
            list: self,
            next: 0,
        }
    }
}

/// The values of an [`InlineVec`], by value.
pub struct IntoIter<T: Blank, const N: usize> {
    list: InlineVec<T, N>,
    next: usize,
}

impl<T: Blank, const N: usize> Iterator for IntoIter<T, N> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        let value = self.list.get(self.next).copied();
        self.next += 1;
        value
    }
}

impl<'a, T: Blank, const N: usize> IntoIterator for &'a InlineVec<T, N> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a, T: Blank, const N: usize> IntoIterator for &'a mut InlineVec<T, N> {
    type Item = &'a mut T;
    type IntoIter = std::slice::IterMut<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pushes_removes_and_reads_like_a_vec() {
        let mut v: InlineVec<u32, 4> = InlineVec::new();
        v.extend([1, 2, 3]);
        assert_eq!(&*v, &[1, 2, 3]);
        assert_eq!(v.remove(0), 1);
        assert_eq!(&*v, &[2, 3]);
        v.push(4);
        v.push(5);
        assert_eq!(&*v, &[2, 3, 4, 5]);
        assert_eq!(v.remove(2), 4);
        assert_eq!(&*v, &[2, 3, 5]);
        v[0] = 9;
        assert_eq!(v.first(), Some(&9));
        let w = v;
        assert_eq!(w, v);
        v.clear();
        assert!(v.is_empty());
        assert_ne!(w, v);
    }

    #[test]
    #[should_panic(expected = "holds 2 at most")]
    fn refuses_more_than_it_holds() {
        let mut v: InlineVec<u8, 2> = InlineVec::new();
        v.extend([1, 2, 3]);
    }
}
