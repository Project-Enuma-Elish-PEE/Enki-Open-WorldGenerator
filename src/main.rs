//! Binário do desktop. No Android o ponto de entrada é `enki::app::android_main`
//! (o app é empacotado como `cdylib`, não como executável).

#[cfg(not(target_os = "android"))]
fn main() {
    enki::app::main()
}
