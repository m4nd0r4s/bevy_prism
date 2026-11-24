//! Validação Rust↔shader de bindings (proposta §5.5, spike H Q3).

use prism_bevy_compat::shader::TextureFormat;

use crate::diagnostic::ShaderDiagnostic;
use crate::reflection::{BINDING_MISMATCH, BindingInfo, BindingKind, StorageAccess};

/// Tipo de recurso que o lado Rust fornece para um binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExpectedKind {
    /// Uniform buffer.
    Uniform,
    /// Storage buffer.
    Storage {
        /// `true` se o Rust declara o buffer como só leitura (layout `read_only`).
        read_only: bool,
    },
    /// Storage texture, opcionalmente com formato e acesso.
    StorageTexture {
        /// Formato fornecido pelo Rust, se conhecido.
        format: Option<TextureFormat>,
        /// Acesso fornecido pelo Rust, se conhecido.
        access: Option<StorageAccess>,
    },
    /// Textura amostrada.
    Texture,
    /// Sampler.
    Sampler,
}

/// O que o lado Rust declara para um binding (gerado por `#[derive(Kernel)]`, por exemplo).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpectedBinding {
    /// Nome do binding (igual ao nome original da `var` no shader).
    pub name: String,
    /// Tipo de recurso.
    pub kind: ExpectedKind,
    /// Bytes por elemento do lado Rust (para arrays em storage buffers).
    pub elem_size: Option<u64>,
    /// Tamanho total do tipo do lado Rust (para uniforms e structs).
    pub size: Option<u64>,
    /// Tipo Rust para as mensagens, ex.: `GpuBuffer<Vec3>`.
    pub rust_type: String,
    /// Posição no código Rust, ex.: `src/boids.rs:22:5`.
    pub rust_location: Option<String>,
}

impl ExpectedBinding {
    /// Storage buffer com `elem_size` bytes por elemento.
    pub fn storage(name: impl Into<String>, read_only: bool, elem_size: u64) -> Self {
        Self {
            name: name.into(),
            kind: ExpectedKind::Storage { read_only },
            elem_size: Some(elem_size),
            size: None,
            rust_type: String::new(),
            rust_location: None,
        }
    }

    /// Uniform buffer de `size` bytes.
    pub fn uniform(name: impl Into<String>, size: u64) -> Self {
        Self {
            name: name.into(),
            kind: ExpectedKind::Uniform,
            elem_size: None,
            size: Some(size),
            rust_type: String::new(),
            rust_location: None,
        }
    }

    /// Binding de qualquer outro tipo, sem tamanhos.
    pub fn new(name: impl Into<String>, kind: ExpectedKind) -> Self {
        Self {
            name: name.into(),
            kind,
            elem_size: None,
            size: None,
            rust_type: String::new(),
            rust_location: None,
        }
    }

    /// Define o tipo Rust exibido nas mensagens.
    pub fn with_rust_type(mut self, ty: impl Into<String>) -> Self {
        self.rust_type = ty.into();
        self
    }

    /// Define a posição no código Rust exibida nas mensagens.
    pub fn with_rust_location(mut self, loc: impl Into<String>) -> Self {
        self.rust_location = Some(loc.into());
        self
    }

    fn rust_desc(&self) -> String {
        let ty = if self.rust_type.is_empty() {
            "o tipo Rust".to_string()
        } else {
            format!("`{}`", self.rust_type)
        };
        match &self.rust_location {
            Some(loc) => format!("{ty} ({loc})"),
            None => ty,
        }
    }
}

fn kind_name(kind: &BindingKind) -> String {
    match kind {
        BindingKind::Uniform => "var<uniform>".into(),
        BindingKind::Storage { read_only: true } => "var<storage, read>".into(),
        BindingKind::Storage { read_only: false } => "var<storage, read_write>".into(),
        BindingKind::StorageTexture { .. } => "storage texture".into(),
        BindingKind::Texture { .. } => "textura amostrada".into(),
        BindingKind::Sampler { .. } => "sampler".into(),
        _ => "recurso".into(),
    }
}

fn expected_kind_name(kind: &ExpectedKind) -> &'static str {
    match kind {
        ExpectedKind::Uniform => "uniform buffer",
        ExpectedKind::Storage { read_only: true } => "storage buffer só leitura",
        ExpectedKind::Storage { read_only: false } => "storage buffer read_write",
        ExpectedKind::StorageTexture { .. } => "storage texture",
        ExpectedKind::Texture => "textura amostrada",
        ExpectedKind::Sampler => "sampler",
    }
}

/// Valida o que o Rust fornece (`expected`) contra o binding refletido do shader.
///
/// Verifica o tipo de recurso, o acesso (Rust só leitura × shader escreve), o tamanho por
/// elemento (stride) dos arrays, o tamanho de uniforms/structs e o formato de storage textures.
/// O erro sai no formato da proposta §5.5:
///
/// ```text
/// error[prism::binding]: tipo incompatível no binding `velocities`: shader espera 16 bytes/elem, Rust fornece 12
/// ```
pub fn validate_binding(
    expected: &ExpectedBinding,
    reflected: &BindingInfo,
) -> Result<(), ShaderDiagnostic> {
    let name = &expected.name;
    let base = |msg: String| {
        ShaderDiagnostic::error(msg)
            .with_code(BINDING_MISMATCH)
            .with_location(reflected.location.clone())
    };

    let kind_ok = matches!(
        (&expected.kind, &reflected.kind),
        (ExpectedKind::Uniform, BindingKind::Uniform)
            | (ExpectedKind::Texture, BindingKind::Texture { .. })
            | (ExpectedKind::Sampler, BindingKind::Sampler { .. })
            | (
                ExpectedKind::StorageTexture { .. },
                BindingKind::StorageTexture { .. }
            )
            | (ExpectedKind::Storage { .. }, BindingKind::Storage { .. })
    );
    if !kind_ok {
        return Err(base(format!(
            "tipo de recurso incompatível no binding `{name}`: shader declara {}, Rust fornece {}",
            kind_name(&reflected.kind),
            expected_kind_name(&expected.kind)
        ))
        .with_label(format!("declarado como `{}`", reflected.ty))
        .with_note(format!("lado Rust: {}", expected.rust_desc())));
    }

    if let (ExpectedKind::Storage { read_only: true }, BindingKind::Storage { read_only: false }) =
        (&expected.kind, &reflected.kind)
    {
        return Err(base(format!(
            "acesso incompatível no binding `{name}`: shader declara `read_write`, Rust fornece só leitura"
        ))
        .with_label("o shader pode escrever aqui")
        .with_help("declare o binding como `read_write` no Rust ou como `var<storage, read>` no shader"));
    }

    if let (Some(rust), Some(shader)) = (expected.elem_size, reflected.stride)
        && rust != shader
    {
        let mut d = base(format!(
            "tipo incompatível no binding `{name}`: shader espera {shader} bytes/elem, Rust fornece {rust}"
        ))
        .with_label(format!("`{}`: shader espera {shader} bytes/elem", reflected.ty))
        .with_note(format!(
            "{} fornece {rust} bytes/elem (bytemuck, sem padding)",
            expected.rust_desc()
        ));
        d = d.with_help(if reflected.ty.contains("vec3") && rust * 4 == shader * 3 {
            "`vec3` tem alinhamento de 16 bytes no WGSL: use GpuBuffer<Vec4>/Vec3A, ou um #[derive(GpuType)] com auto_pad".to_string()
        } else {
            "use um #[derive(GpuType)] (com `auto_pad`) para gerar o tipo WGSL a partir do Rust".to_string()
        });
        return Err(d);
    }

    if let (Some(rust), Some(shader)) = (expected.size, reflected.size)
        && rust != shader
        && reflected.stride.is_none()
    {
        return Err(base(format!(
            "tamanho incompatível no binding `{name}`: shader espera {shader} bytes, Rust fornece {rust}"
        ))
        .with_label(format!("`{}` tem {shader} bytes no layout do WGSL", reflected.ty))
        .with_note(format!("{} tem {rust} bytes", expected.rust_desc()))
        .with_help("use um #[derive(GpuType)] (com `auto_pad`) para gerar o tipo WGSL a partir do Rust"));
    }

    if let (
        ExpectedKind::StorageTexture { format, access },
        BindingKind::StorageTexture {
            format: sf,
            access: sa,
            ..
        },
    ) = (&expected.kind, &reflected.kind)
    {
        if let Some(f) = format
            && f != sf
        {
            return Err(base(format!(
                "formato incompatível na storage texture `{name}`: shader declara {sf:?}, Rust fornece {f:?}"
            ))
            .with_label(format!("declarado como `{}`", reflected.ty)));
        }
        if let Some(a) = access
            && a != sa
        {
            return Err(base(format!(
                "acesso incompatível na storage texture `{name}`: shader declara {sa:?}, Rust fornece {a:?}"
            ))
            .with_label(format!("declarado como `{}`", reflected.ty)));
        }
    }
    Ok(())
}
