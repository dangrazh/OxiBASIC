#[cfg(not(test))]
mod backend {
    use std::sync::{Arc, Mutex};

    use eframe::egui;

    use crate::vm::{VmError, VmResult};

    pub fn show_msg_box(
        title: &str,
        prompt: &str,
        buttons: &[(i64, &'static str)],
        default_result: i64,
    ) -> VmResult<i64> {
        let result = Arc::new(Mutex::new(None));
        let app_result = Arc::clone(&result);
        let window_title = if title.is_empty() {
            "VB6 MsgBox".to_string()
        } else {
            title.to_string()
        };
        let options = dialog_options(&window_title, [380.0, 160.0]);

        eframe::run_native(
            &window_title,
            options,
            Box::new(move |_| {
                Ok(Box::new(MsgBoxApp {
                    prompt: prompt.to_string(),
                    buttons: buttons.to_vec(),
                    result: app_result,
                }))
            }),
        )
        .map_err(|error| VmError::runtime(format!("failed to show MsgBox dialog: {error}")))?;

        Ok(result.lock().map_err(lock_error)?.unwrap_or(default_result))
    }

    pub fn show_input_box(title: &str, prompt: &str, default: &str) -> VmResult<String> {
        let result = Arc::new(Mutex::new(None));
        let app_result = Arc::clone(&result);
        let window_title = if title.is_empty() {
            "VB6 InputBox".to_string()
        } else {
            title.to_string()
        };
        let options = dialog_options(&window_title, [420.0, 190.0]);

        eframe::run_native(
            &window_title,
            options,
            Box::new(move |_| {
                Ok(Box::new(InputBoxApp {
                    prompt: prompt.to_string(),
                    text: default.to_string(),
                    result: app_result,
                }))
            }),
        )
        .map_err(|error| VmError::runtime(format!("failed to show InputBox dialog: {error}")))?;

        Ok(result
            .lock()
            .map_err(lock_error)?
            .clone()
            .unwrap_or_default())
    }

    fn dialog_options(title: &str, size: [f32; 2]) -> eframe::NativeOptions {
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title(title)
                .with_inner_size(size)
                .with_resizable(false),
            ..Default::default()
        }
    }

    fn lock_error<T>(_: std::sync::PoisonError<T>) -> VmError {
        VmError::runtime("dialog state became poisoned")
    }

    struct MsgBoxApp {
        prompt: String,
        buttons: Vec<(i64, &'static str)>,
        result: Arc<Mutex<Option<i64>>>,
    }

    impl eframe::App for MsgBoxApp {
        fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.add_space(8.0);
                ui.label(&self.prompt);
                ui.add_space(12.0);

                ui.horizontal(|ui| {
                    for (result_code, label) in &self.buttons {
                        if ui.button(*label).clicked() {
                            if let Ok(mut result) = self.result.lock() {
                                *result = Some(*result_code);
                            }
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            break;
                        }
                    }
                });
            });
        }
    }

    struct InputBoxApp {
        prompt: String,
        text: String,
        result: Arc<Mutex<Option<String>>>,
    }

    impl eframe::App for InputBoxApp {
        fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.add_space(8.0);
                ui.label(&self.prompt);
                ui.add_space(8.0);

                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.text)
                        .desired_width(f32::INFINITY)
                        .hint_text("Value"),
                );

                if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                    self.accept(ctx);
                }

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.button("OK").clicked() {
                        self.accept(ctx);
                    }
                    if ui.button("Cancel").clicked() {
                        self.cancel(ctx);
                    }
                });

                if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                    self.cancel(ctx);
                }
            });
        }
    }

    impl InputBoxApp {
        fn accept(&mut self, ctx: &egui::Context) {
            if let Ok(mut result) = self.result.lock() {
                *result = Some(self.text.clone());
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        fn cancel(&mut self, ctx: &egui::Context) {
            if let Ok(mut result) = self.result.lock() {
                *result = Some(String::new());
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

#[cfg(test)]
mod backend {
    use crate::vm::VmResult;

    pub fn show_msg_box(
        _title: &str,
        _prompt: &str,
        _buttons: &[(i64, &'static str)],
        default_result: i64,
    ) -> VmResult<i64> {
        Ok(default_result)
    }

    pub fn show_input_box(_title: &str, _prompt: &str, default: &str) -> VmResult<String> {
        Ok(default.to_string())
    }
}

pub use backend::{show_input_box, show_msg_box};
