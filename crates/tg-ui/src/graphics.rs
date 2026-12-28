//! Resolve renderer preferences before Iced starts and report its actual compositor.

use tg_app::persist::{GraphicsApi, Preferences, RendererPref};

pub(crate) fn apis(windows: bool) -> &'static [GraphicsApi] {
    use GraphicsApi::{Auto, Dx12, Gl, Vulkan};
    if windows {
        &[Auto, Vulkan, Dx12, Gl]
    } else {
        &[Auto, Vulkan, Gl]
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Launch {
    iced_backend: Option<&'static str>,
    wgpu_backend: Option<&'static str>,
    gpu_requested: bool,
    pub(crate) override_note: Option<&'static str>,
}

impl Launch {
    /// Apply only absent variables, before Iced creates the first window.
    pub(crate) fn configure(prefs: &Preferences) -> Self {
        let env = std::env::var_os("ICED_BACKEND");
        let choice = resolve(
            prefs.renderer,
            prefs.graphics_api,
            env.as_ref().map(|v| v.to_str().unwrap_or_default()),
            std::env::var_os("WGPU_BACKEND").is_some(),
            cfg!(windows),
        );
        if let Some(backend) = choice.iced_backend {
            std::env::set_var("ICED_BACKEND", backend);
        }
        if let Some(api) = choice.wgpu_backend {
            std::env::set_var("WGPU_BACKEND", api);
        }
        choice
    }

    pub(crate) fn fallback(self, backend: &str) -> Option<&'static str> {
        if !self.gpu_requested || backend != "tiny-skia" {
            None
        } else if self.iced_backend == Some("tiny-skia") {
            Some("DirectX 12 requires Windows. Using tiny-skia. Choose another API to use wgpu.")
        } else {
            Some("wgpu could not start with the requested API. Using tiny-skia for this session.")
        }
    }
}

pub(crate) fn resolve(
    renderer: RendererPref,
    api: GraphicsApi,
    iced: Option<&str>,
    wgpu_override: bool,
    windows: bool,
) -> Launch {
    if let Some(backend) = iced {
        return Launch {
            gpu_requested: backend.split(',').next() == Some("wgpu"),
            override_note: Some(
                "ICED_BACKEND overrides the saved graphics settings for this session.",
            ),
            ..Launch::default()
        };
    }
    let gpu_requested = renderer == RendererPref::Wgpu;
    if !gpu_requested || (!wgpu_override && !apis(windows).contains(&api)) {
        return Launch {
            iced_backend: Some("tiny-skia"),
            gpu_requested,
            ..Launch::default()
        };
    }
    let wgpu_backend = if wgpu_override {
        None
    } else {
        match api {
            GraphicsApi::Auto => windows.then_some("dx12"),
            GraphicsApi::Vulkan => Some("vulkan"),
            GraphicsApi::Dx12 => Some("dx12"),
            GraphicsApi::Gl => Some("gl"),
        }
    };
    // Iced tries each compositor in order if initialization returns an error.
    Launch {
        iced_backend: Some("wgpu,tiny-skia"),
        wgpu_backend,
        gpu_requested,
        override_note: wgpu_override
            .then_some("WGPU_BACKEND overrides the saved graphics API for this session."),
    }
}

#[derive(Debug, Default)]
pub(crate) struct Active {
    pub(crate) backend: String,
    pub(crate) adapter: String,
}

impl Active {
    pub(crate) fn renderer(&self) -> String {
        match self.backend.as_str() {
            "" => "Detecting…".into(),
            "tiny-skia" => "tiny-skia".into(),
            "Dx12" => "wgpu · DirectX 12".into(),
            "Gl" => "wgpu · OpenGL".into(),
            name => format!("wgpu · {name}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use GraphicsApi::{Auto, Dx12, Gl, Vulkan};
    use RendererPref::Wgpu;

    #[test]
    fn graphics_api_choices_match_the_platform_and_wgpu_names() {
        assert_eq!(apis(true), &[Auto, Vulkan, Dx12, Gl]);
        assert_eq!(apis(false), &[Auto, Vulkan, Gl]);
        for (api, backend) in [
            (Auto, "dx12"),
            (Vulkan, "vulkan"),
            (Dx12, "dx12"),
            (Gl, "gl"),
        ] {
            let choice = resolve(Wgpu, api, None, false, true);
            assert_eq!(choice.iced_backend, Some("wgpu,tiny-skia"));
            assert_eq!(choice.wgpu_backend, Some(backend));
        }
        assert_eq!(resolve(Wgpu, Auto, None, false, false).wgpu_backend, None);
        assert_eq!(
            resolve(Wgpu, Gl, None, false, false).wgpu_backend,
            Some("gl")
        );
        let moved = resolve(Wgpu, Dx12, None, false, false);
        assert_eq!(moved.iced_backend, Some("tiny-skia"));
        assert_eq!(moved.wgpu_backend, None);
        assert!(moved.fallback("tiny-skia").unwrap().contains("DirectX"));
    }

    #[test]
    fn graphics_fallback_depends_on_the_active_compositor() {
        let choice = resolve(Wgpu, Vulkan, None, false, true);
        assert!(choice.fallback("tiny-skia").is_some());
        assert_eq!(choice.fallback("Vulkan"), None);
        assert_eq!(choice.fallback(""), None);
        for (backend, expected) in [
            ("Dx12", "wgpu · DirectX 12"),
            ("Gl", "wgpu · OpenGL"),
            ("tiny-skia", "tiny-skia"),
        ] {
            let active = Active {
                backend: backend.into(),
                ..Active::default()
            };
            assert_eq!(active.renderer(), expected);
        }
    }

    #[test]
    fn renderer_resolution_env_wins_and_auto_is_tiny_skia() {
        for software in [RendererPref::Auto, RendererPref::TinySkia] {
            let choice = resolve(software, Vulkan, None, false, true);
            assert_eq!(choice.iced_backend, Some("tiny-skia"));
            assert_eq!(choice.wgpu_backend, None);
            assert_eq!(choice.fallback("tiny-skia"), None);
        }
        let forced = resolve(Wgpu, Gl, Some("tiny-skia"), false, true);
        assert_eq!(forced.iced_backend, None);
        assert_eq!(forced.wgpu_backend, None);
        assert_eq!(forced.fallback("tiny-skia"), None);
        assert!(forced.override_note.unwrap().contains("ICED_BACKEND"));
        let forced = resolve(RendererPref::TinySkia, Auto, Some("wgpu"), false, true);
        assert_eq!(forced.iced_backend, None);
        assert_eq!(forced.wgpu_backend, None);
        let api = resolve(Wgpu, Dx12, None, true, false);
        assert_eq!(api.iced_backend, Some("wgpu,tiny-skia"));
        assert_eq!(api.wgpu_backend, None);
        assert!(api.override_note.unwrap().contains("WGPU_BACKEND"));
        assert!(api.fallback("tiny-skia").is_some());
        assert_eq!(api.fallback("Gl"), None);
    }
}
