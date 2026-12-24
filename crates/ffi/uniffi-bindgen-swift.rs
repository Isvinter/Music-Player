//! Generates the Swift bindings from the compiled library.
//! Built only with `--features bindgen`.

fn main() {
    uniffi::uniffi_bindgen_swift()
}
