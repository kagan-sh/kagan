fn main() {
    embed_resource::compile_for_everything("resources/windows/gpui.rc", embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
