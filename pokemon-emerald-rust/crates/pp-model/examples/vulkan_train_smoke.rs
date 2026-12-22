use candle_core::{Device, Var};
use candle_nn::{AdamW, Optimizer, ParamsAdamW};

fn main() -> anyhow::Result<()> {
    let dev = match Device::new_vulkan(0) {
        Ok(d) => d,
        Err(e) => {
            println!("vulkan_unavailable: {e}");
            return Ok(());
        }
    };
    let x = Var::new(0f32, &dev)?;
    let params = ParamsAdamW {
        lr: 0.1,
        ..Default::default()
    };
    let mut opt = AdamW::new(vec![x.clone()], params)?;
    for _ in 0..100 {
        let diff = (x.as_tensor() - 4.2)?;
        let loss = (&diff * &diff)?;
        opt.backward_step(&loss)?;
    }
    let value = x.as_tensor().to_device(&Device::Cpu)?.to_scalar::<f32>()?;
    println!("vulkan_adamw_value={value}");
    Ok(())
}
