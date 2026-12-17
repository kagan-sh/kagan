pub use crate::base::{VirtualList, VirtualListScrollHandle, h_virtual_list, v_virtual_list};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_handle_is_the_base_type_and_a_scrollbar_handle() {
        fn accepts_base(_: crate::base::VirtualListScrollHandle) {}
        fn accepts_scrollbar(_: impl crate::component::scroll::ScrollbarHandle) {}
        fn legacy_list_is_base(value: crate::component::VirtualList) {
            fn accepts_base(_: crate::base::VirtualList) {}
            accepts_base(value);
        }

        let handle: crate::component::VirtualListScrollHandle = VirtualListScrollHandle::new();
        accepts_base(handle.clone());
        accepts_scrollbar(handle);
        let _ = legacy_list_is_base;
    }
}
