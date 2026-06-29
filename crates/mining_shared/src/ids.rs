// IDs и newtype-обёртки (TASKS.md T1.1).
// Все entity-ID — u32; Money — единственный i64 (см. types.rs).

macro_rules! id_newtype {
    ($(#[$meta:meta])* $vis:vis struct $name:ident;) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        $vis struct $name(pub u32);

        impl $name {
            #[inline]
            pub const fn new(value: u32) -> Self {
                Self(value)
            }

            #[inline]
            pub const fn get(self) -> u32 {
                self.0
            }
        }

        impl From<u32> for $name {
            #[inline]
            fn from(value: u32) -> Self {
                Self(value)
            }
        }

        impl From<$name> for u32 {
            #[inline]
            fn from(value: $name) -> Self {
                value.0
            }
        }
    };
}

id_newtype! {
    /// Идентификатор ресурса (T1.3 ResourceDef.id).
    pub struct ResourceId;
}
id_newtype! {
    /// Идентификатор клетки на уровне.
    pub struct CellId;
}
id_newtype! {
    /// Идентификатор чанка (32x32 клетки, SYSTEM.md §4).
    pub struct ChunkId;
}
id_newtype! {
    /// Идентификатор уровня (depth).
    pub struct LevelId;
}
id_newtype! {
    /// Идентификатор работника (SYSTEM.md §8).
    pub struct WorkerId;
}
id_newtype! {
    /// Идентификатор склада (SYSTEM.md §10).
    pub struct StorageId;
}
id_newtype! {
    /// Идентификатор заказа (SYSTEM.md §11).
    pub struct OrderId;
}
