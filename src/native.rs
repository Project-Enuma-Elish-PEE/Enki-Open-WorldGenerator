//! ABI C da biblioteca dinâmica, para o launcher Java via FFM.
//!
//! O mundo gerado fica atrás de um ponteiro opaco (`EnkiWorld`): o Java abre,
//! lê os vetores por ponteiro (sem cópia), grava mapas/cache e fecha.

use std::ffi::{c_char, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;

use crate::terrain::{self, Params, Shape, World};

/// Mundo + parâmetros que o geraram.
pub struct EnkiWorld {
    world: World,
    params: Params,
}

thread_local! {
    static LAST_ERROR: std::cell::RefCell<CString> =
        std::cell::RefCell::new(CString::new("").unwrap());
}

fn set_error(msg: impl Into<String>) {
    let msg = msg.into().replace('\0', " ");
    LAST_ERROR.with(|e| *e.borrow_mut() = CString::new(msg).unwrap_or_default());
}

fn cstr(p: *const c_char) -> Option<String> {
    if p.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(p) }.to_str().ok().map(|s| s.to_string())
}

/// Última mensagem de erro da thread (vazio = sem erro).
#[no_mangle]
pub extern "C" fn enki_last_error() -> *const c_char {
    LAST_ERROR.with(|e| e.borrow().as_ptr())
}

/// Versão da ABI: aumenta quando a assinatura muda.
#[no_mangle]
pub extern "C" fn enki_abi_version() -> u32 {
    1
}

/// Gera (ou carrega do cache) um mundo. `droplets = 0` = automático.
/// `cache_dir` pode ser nulo/vazio para não usar cache.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn enki_open(
    seed: u32,
    n: u32,
    world: f32,
    sea: f32,
    droplets: u32,
    river: f32,
    temp: f32,
    shape: u32,
    aspect: f32,
    sides: u32,
    round: f32,
    cache_dir: *const c_char,
) -> *mut EnkiWorld {
    let out = catch_unwind(AssertUnwindSafe(|| {
        let n = n as usize;
        if !(2..=16_384).contains(&n) {
            set_error(format!("grade inválida: {n}"));
            return ptr::null_mut();
        }
        let droplets = if droplets == 0 {
            ((n as f64) * (n as f64) * 0.125).min(u32::MAX as f64) as u32
        } else {
            droplets
        };
        let p = Params {
            seed,
            n,
            world,
            sea,
            droplets,
            river,
            temp,
            shape: Shape::from_code(shape),
            aspect,
            sides,
            round,
        };
        let w = match cstr(cache_dir) {
            Some(dir) if !dir.is_empty() => match crate::persist::load(&dir, &p) {
                Ok(Some(w)) => w,
                _ => {
                    let w = terrain::generate(&p);
                    let _ = crate::persist::save(&dir, &p, &w);
                    w
                }
            },
            _ => terrain::generate(&p),
        };
        Box::into_raw(Box::new(EnkiWorld { world: w, params: p }))
    }));
    out.unwrap_or_else(|_| {
        set_error("pânico durante a geração");
        ptr::null_mut()
    })
}

unsafe fn wref<'a>(w: *const EnkiWorld) -> Option<&'a EnkiWorld> {
    w.as_ref()
}

/// Lado do mundo em células.///
/// # Safety
/// `w` deve ser nulo ou um ponteiro válido de [`enki_open`] ainda não liberado
/// com [`enki_free`].
#[no_mangle]
pub unsafe extern "C" fn enki_n(w: *const EnkiWorld) -> u32 {
    unsafe { wref(w) }.map_or(0, |w| w.world.n as u32)
}

/// Tamanho do mundo em metros.///
/// # Safety
/// `w` deve ser nulo ou um ponteiro válido de [`enki_open`] ainda não liberado
/// com [`enki_free`].
#[no_mangle]
pub unsafe extern "C" fn enki_world_size(w: *const EnkiWorld) -> f32 {
    unsafe { wref(w) }.map_or(0.0, |w| w.world.world)
}

/// Nível do mar.///
/// # Safety
/// `w` deve ser nulo ou um ponteiro válido de [`enki_open`] ainda não liberado
/// com [`enki_free`].
#[no_mangle]
pub unsafe extern "C" fn enki_sea(w: *const EnkiWorld) -> f32 {
    unsafe { wref(w) }.map_or(0.0, |w| w.world.sea)
}

/// Altura por célula (`n×n`), ponteiro para o início do vetor
/// (sem cópia, válido até [`enki_free`]).///
/// # Safety
/// `w` deve ser nulo ou um ponteiro válido de [`enki_open`] ainda não liberado
/// com [`enki_free`].
#[no_mangle]
pub unsafe extern "C" fn enki_height(w: *const EnkiWorld) -> *const f32 {
    unsafe { wref(w) }.map_or(ptr::null(), |w| w.world.height.as_ptr())
}

/// Água por célula (`n×n`), sem cópia (válido até [`enki_free`]).///
/// # Safety
/// `w` deve ser nulo ou um ponteiro válido de [`enki_open`] ainda não liberado
/// com [`enki_free`].
#[no_mangle]
pub unsafe extern "C" fn enki_water(w: *const EnkiWorld) -> *const f32 {
    unsafe { wref(w) }.map_or(ptr::null(), |w| w.world.water.as_ptr())
}

/// Rio por célula (`n×n`), sem cópia (válido até [`enki_free`]).///
/// # Safety
/// `w` deve ser nulo ou um ponteiro válido de [`enki_open`] ainda não liberado
/// com [`enki_free`].
#[no_mangle]
pub unsafe extern "C" fn enki_river(w: *const EnkiWorld) -> *const f32 {
    unsafe { wref(w) }.map_or(ptr::null(), |w| w.world.river.as_ptr())
}

/// Temperatura por célula (`n×n`), sem cópia (válido até [`enki_free`]).///
/// # Safety
/// `w` deve ser nulo ou um ponteiro válido de [`enki_open`] ainda não liberado
/// com [`enki_free`].
#[no_mangle]
pub unsafe extern "C" fn enki_temp(w: *const EnkiWorld) -> *const f32 {
    unsafe { wref(w) }.map_or(ptr::null(), |w| w.world.temp.as_ptr())
}

/// Umidade por célula (`n×n`), sem cópia (válido até [`enki_free`]).///
/// # Safety
/// `w` deve ser nulo ou um ponteiro válido de [`enki_open`] ainda não liberado
/// com [`enki_free`].
#[no_mangle]
pub unsafe extern "C" fn enki_humid(w: *const EnkiWorld) -> *const f32 {
    unsafe { wref(w) }.map_or(ptr::null(), |w| w.world.humid.as_ptr())
}

/// Cor RGBA por célula (`n×n×4`), sem cópia (válido até [`enki_free`]).///
/// # Safety
/// `w` deve ser nulo ou um ponteiro válido de [`enki_open`] ainda não liberado
/// com [`enki_free`].
#[no_mangle]
pub unsafe extern "C" fn enki_color(w: *const EnkiWorld) -> *const u8 {
    unsafe { wref(w) }.map_or(ptr::null(), |w| w.world.color.as_ptr() as *const u8)
}

/// Máscara de bioma por célula (`n×n`), sem cópia (válido até [`enki_free`]).///
/// # Safety
/// `w` deve ser nulo ou um ponteiro válido de [`enki_open`] ainda não liberado
/// com [`enki_free`].
#[no_mangle]
pub unsafe extern "C" fn enki_mask(w: *const EnkiWorld) -> *const u8 {
    unsafe { wref(w) }.map_or(ptr::null(), |w| w.world.mask.as_ptr())
}

/// Grava biomas/relevo/água em `<out>/<mundo>/`. 0 = ok, -1 = erro.
///
/// # Safety
/// `w` deve ser nulo ou um ponteiro válido de [`enki_open`] ainda não liberado,
/// e `out` deve ser nulo ou uma string C válida.
#[no_mangle]
pub unsafe extern "C" fn enki_write_maps(w: *const EnkiWorld, out: *const c_char) -> i32 {
    let r = catch_unwind(AssertUnwindSafe(|| {
        let (Some(w), Some(out)) = (unsafe { wref(w) }, cstr(out)) else {
            set_error("ponteiro nulo");
            return -1;
        };
        crate::maps::dump_maps(&w.world, &w.params, &out, "", None);
        0
    }));
    r.unwrap_or_else(|_| {
        set_error("pânico ao gravar os mapas");
        -1
    })
}

/// Grava o mundo em cache. 0 = ok, -1 = erro.
///
/// # Safety
/// `w` deve ser nulo ou um ponteiro válido de [`enki_open`] ainda não liberado,
/// e `cache_dir` deve ser nulo ou uma string C válida.
#[no_mangle]
pub unsafe extern "C" fn enki_save(w: *const EnkiWorld, cache_dir: *const c_char) -> i32 {
    let r = catch_unwind(AssertUnwindSafe(|| {
        let (Some(w), Some(dir)) = (unsafe { wref(w) }, cstr(cache_dir)) else {
            set_error("ponteiro nulo");
            return -1;
        };
        match crate::persist::save(&dir, &w.params, &w.world) {
            Ok(_) => 0,
            Err(e) => {
                set_error(format!("não consegui gravar o cache: {e}"));
                -1
            }
        }
    }));
    r.unwrap_or_else(|_| {
        set_error("pânico ao gravar o cache");
        -1
    })
}

/// Libera o mundo devolvido por [`enki_open`].
///
/// # Safety
/// `w` deve ser nulo ou um ponteiro de [`enki_open`] que não será mais usado
/// depois desta chamada.
#[no_mangle]
pub unsafe extern "C" fn enki_free(w: *mut EnkiWorld) {
    if w.is_null() {
        return;
    }
    unsafe { drop(Box::from_raw(w)) };
}
