use std::marker::PhantomData;

use crate::dao::View;

#[repr(transparent)]
pub struct ColumnName<T>(&'static str, PhantomData<T>)
where
    T: View;

impl<T> Clone for ColumnName<T>
where
    T: View,
{
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for ColumnName<T> where T: View {}

impl<T> AsRef<str> for ColumnName<T>
where
    T: View,
{
    fn as_ref(&self) -> &str {
        self.0
    }
}

impl<T> std::fmt::Display for ColumnName<T>
where
    T: View,
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl<T> ColumnName<T>
where
    T: View,
{
    pub const fn new(value: &'static str) -> Self {
        Self(value, PhantomData)
    }
}

/// Writes `a, b, c` into `out`.
pub(crate) fn write_column_list<T: View>(out: &mut String, columns: &[ColumnName<T>]) {
    for (i, column) in columns.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(column.as_ref());
    }
}
