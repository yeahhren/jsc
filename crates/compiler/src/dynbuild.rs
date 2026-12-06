use crate::codegen::{make_isa, IsaOptions};
use crate::link::{self, Runtime};
use crate::{BuildReport, CompileOptions, Timings};
use anyhow::{anyhow, Result};
use cranelift_module::{DataDescription, Linkage, Module};
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

pub fn image_object(image: &[u8], opts: &CompileOptions) -> Result<Vec<u8>> {
    let isa = make_isa(&IsaOptions {
        triple: opts.target.clone(),
        opt_speed: opts.optimize,
        pic: true,
        verify: opts.verify,
        native_cpu: opts.native_cpu,
        fast_regalloc: !opts.optimize,
    })?;
    let builder = cranelift_object::ObjectBuilder::new(isa, "jsc_image", cranelift_module::default_libcall_names())?;
    let mut module = cranelift_object::ObjectModule::new(builder);
    let data = module.declare_data("jsc_image", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define(image.to_vec().into_boxed_slice());
    module.define_data(data, &d)?;
    let len = module.declare_data("jsc_image_len", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define((image.len() as u64).to_le_bytes().to_vec().into_boxed_slice());
    module.define_data(len, &d)?;
    module.finish().emit().map_err(|e| anyhow!("object emission failed: {e}"))
}

pub fn build_executable(src: &Path, out: &Path, opts: &CompileOptions) -> Result<BuildReport> {
    let text = std::fs::read_to_string(src).map_err(|e| anyhow!("cannot read {}: {e}", src.display()))?;
    let t0 = Instant::now();
    let origin: Rc<str> = Rc::from(src.to_string_lossy().as_ref());
    let code = jsc_engine::compiler::compile_script_in(&text, origin).map_err(|e| anyhow!("{}", e.0))?;
    let image = jsc_engine::image::encode(&code).map_err(|e| anyhow!(e))?;
    let mut t = Timings::default();
    t.parse = t0.elapsed();
    let t1 = Instant::now();
    let obj = image_object(&image, opts)?;
    t.codegen = t1.elapsed();
    let t2 = Instant::now();
    let exe = link::link_with(&obj, out, opts.target.as_deref(), Runtime::Dynamic)?;
    t.link = t2.elapsed();
    Ok(BuildReport { timings: t, object_bytes: obj.len(), exe })
}
