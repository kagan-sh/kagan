macro_rules! forward_field {
    ($field:ident) => {
        $field
    };
    ($field:ident: into) => {
        $field.into()
    };
    ($field:ident: map) => {
        $field.map(Into::into)
    };
    ($field:ident: boxed) => {
        Box::new((*$field).into())
    };
}

macro_rules! forward_tuple {
    ($field:ident) => {
        $field
    };
    ($field:ident: into) => {
        $field.into()
    };
    ($field:ident: boxed) => {
        Box::new((*$field).into())
    };
}

macro_rules! forward_enum {
    (
        $from:ident => $to:ty {
            $(
                $variant:ident $({ $($field:ident $(: $mode:ident)?),* $(,)? })? $(($tuple:ident $(: $tmode:ident)?))?
                ;
            )+
        }
    ) => {
        impl From<$from> for $to {
            fn from(value: $from) -> Self {
                match value {
                    $(
                        $from::$variant $({ $($field),* })? $(($tuple))?
                            => Self::$variant $({ $($field: forward_field!($field $(: $mode)?)),* })? $( (forward_tuple!($tuple $(: $tmode)?)) )?,
                    )*
                }
            }
        }
    };
}

macro_rules! forward_struct {
    (
        $from:ident => $to:ty {
            $($field:ident $(: $mode:ident)?),* $(,)?
        }
    ) => {
        impl From<$from> for $to {
            fn from(value: $from) -> Self {
                let $from { $($field),* } = value;
                Self {
                    $($field: forward_field!($field $(: $mode)?)),*
                }
            }
        }
    };
}

macro_rules! forward_units {
    (
        $(
            $from:ident => $to:ty { $($variant:ident),* $(,)? }
        )*
    ) => {
        $(
            impl From<$from> for $to {
                fn from(value: $from) -> Self {
                    match value {
                        $(<$from>::$variant => Self::$variant),*
                    }
                }
            }
        )*
    };
}

macro_rules! clap_enum {
    (
        $(#[$meta:meta])*
        pub enum $name:ident => $to:ty {
            $(
                $(#[$variant_meta:meta])*
                $variant:ident $({ $( $(#[$field_meta:meta])* $field:ident : $field_ty:ty ),* $(,)? })?
                ;
            )+
        }
    ) => {
        $(#[$meta])*
        pub enum $name {
            $(
                $(#[$variant_meta])*
                $variant $({ $( $(#[$field_meta])* $field: $field_ty ),* })?
            ),+
        }

        impl From<$name> for $to {
            fn from(value: $name) -> Self {
                match value {
                    $(
                        $name::$variant $({ $($field),* })?
                            => Self::$variant $({ $($field),* })?,
                    )+
                }
            }
        }
    };
}
