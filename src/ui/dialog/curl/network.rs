use super::*;

impl Dialog {
    pub(super) fn draw_response_summary(
        &mut self,
        scene: &mut Scene,
        bounds: Rect,
        scale: f32,
        hits: &mut Vec<(Rect, Action)>,
    ) -> Option<Rect> {
        let c = scene.colors;
        let Some(response) = &self.curl_ui.response else {
            scene.label(
                Rect {
                    x: bounds.x + 16.0 * scale,
                    y: bounds.y + 6.0 * scale,
                    width: bounds.width - 32.0 * scale,
                    height: 20.0 * scale,
                },
                "Ready",
                c.muted,
            );
            return None;
        };
        let info = response.info.as_ref();
        let fallback = response
            .summary
            .split("  •  ")
            .next()
            .unwrap_or(&response.summary)
            .trim_start_matches("HTTP/1.1 ")
            .trim_start_matches("HTTP/2 ")
            .trim_start_matches("HTTP/3 ");
        let status = info.map_or(fallback, |info| info.status.as_str());
        let tone = if response.success {
            c.success
        } else {
            c.danger
        };
        let available = bounds.width / scale;
        let with_size = info.is_some() && available >= 340.0;
        let metrics_w = if info.is_some() {
            if with_size { 162.0 } else { 80.0 }
        } else {
            0.0
        };
        let badge_w = (status.graphemes(true).count() as f32 * 8.0 + 18.0)
            .clamp(64.0, (available - metrics_w - 64.0).max(64.0));
        let total = badge_w + metrics_w + 42.0;
        let start = bounds.x + (available - total - 12.0).max(12.0) * scale;
        let badge = Rect {
            x: start,
            y: bounds.y + 5.0 * scale,
            width: badge_w * scale,
            height: 22.0 * scale,
        };
        let tint =
            std::array::from_fn(|i| ((u16::from(c.surface[i]) * 4 + u16::from(tone[i])) / 5) as u8);
        scene.rounded(badge, 5.0 * scale, false, tint);
        scene.label_centered(badge, status, tone);
        if let Some(info) = info {
            scene.label_centered(
                Rect {
                    x: badge.x + badge.width,
                    y: bounds.y,
                    width: 80.0 * scale,
                    height: bounds.height,
                },
                format!("•  {:.0} ms", info.elapsed_ms),
                c.muted,
            );
            scene.labels.last_mut().unwrap().bold = false;
            if with_size {
                scene.label_centered(
                    Rect {
                        x: badge.x + badge.width + 80.0 * scale,
                        y: bounds.y,
                        width: 82.0 * scale,
                        height: bounds.height,
                    },
                    format!("•  {}", crate::curl::response::size(info.body_bytes)),
                    c.muted,
                );
                scene.labels.last_mut().unwrap().bold = false;
            }
        }
        let network = Rect {
            x: start + (badge_w + metrics_w + 8.0) * scale,
            y: bounds.y + 2.0 * scale,
            width: 28.0 * scale,
            height: 28.0 * scale,
        };
        let action = Action::Curl(C::NetworkInfo);
        if self.curl_ui.network_open || self.hover.as_ref() == Some(&action) {
            scene.rounded(network, 4.0 * scale, false, c.hover);
        }
        ApiIcon::Internet.draw_in(
            scene,
            Rect {
                x: network.x + 5.0 * scale,
                y: network.y + 5.0 * scale,
                width: 18.0 * scale,
                height: 18.0 * scale,
            },
            if self.curl_ui.network_open {
                c.accent
            } else {
                c.muted
            },
        );
        self.controls.push(action.clone());
        hits.push((network, action));
        Some(network)
    }

    pub(super) fn draw_network_info(
        &mut self,
        scene: &mut Scene,
        sheet: Rect,
        anchor: Option<Rect>,
        scale: f32,
        hits: &mut Vec<(Rect, Action)>,
    ) {
        if !self.curl_ui.network_open {
            return;
        }
        let Some(anchor) = anchor else {
            self.curl_ui.network_open = false;
            return;
        };
        let c = scene.colors;
        let width = (sheet.width - 32.0 * scale).min(480.0 * scale);
        let height = (sheet.height - 64.0 * scale).min(560.0 * scale);
        let menu = Rect {
            x: (anchor.x + anchor.width - width).max(sheet.x + 16.0 * scale),
            y: (anchor.y - height - 6.0 * scale).max(sheet.y + 8.0 * scale),
            width,
            height,
        };
        hits.push((sheet, Action::Curl(C::DismissNetworkInfo)));
        hits.push((menu, Action::Curl(C::NetworkInfo)));
        let labels = scene.labels.len();
        let icons = scene.icons.len();
        panel(scene, menu, scale);
        scene.obscure_labels(labels, menu);
        scene.obscure_icons(icons, menu);
        self.curl_ui.editor_bounds.clear();
        self.controls.clear();
        let close = Rect {
            x: menu.x + menu.width - 38.0 * scale,
            y: menu.y + 8.0 * scale,
            width: 28.0 * scale,
            height: 28.0 * scale,
        };
        ApiIcon::Internet.draw_in(
            scene,
            Rect {
                x: menu.x + 16.0 * scale,
                y: menu.y + 14.0 * scale,
                width: 18.0 * scale,
                height: 18.0 * scale,
            },
            c.accent,
        );
        scene.label_weight(
            Rect {
                x: menu.x + 44.0 * scale,
                y: menu.y + 12.0 * scale,
                width: menu.width - 90.0 * scale,
                height: 24.0 * scale,
            },
            "Connection details",
            c.text,
            true,
        );
        api_button(
            scene,
            close,
            "",
            Some(ApiIcon::Close),
            scale,
            self.hover.as_ref() == Some(&Action::Curl(C::DismissNetworkInfo)),
            false,
            None,
        );
        self.controls.push(Action::Curl(C::DismissNetworkInfo));
        hits.push((close, Action::Curl(C::DismissNetworkInfo)));
        let viewport = Rect {
            x: menu.x + 14.0 * scale,
            y: menu.y + 44.0 * scale,
            width: menu.width - 28.0 * scale,
            height: menu.height - 56.0 * scale,
        };
        let mut body = Scene {
            colors: c,
            ..Default::default()
        };
        let label_w = (viewport.width * 0.4).min(160.0 * scale);
        let value_w = viewport.width - label_w - 12.0 * scale;
        let mut y = viewport.y - self.curl_ui.network_scroll * scale;
        if let Some(info) = self
            .curl_ui
            .response
            .as_ref()
            .and_then(|response| response.info.as_ref())
        {
            for (index, group) in info.groups.iter().enumerate() {
                if index > 0 {
                    body.fill(
                        Rect {
                            x: viewport.x,
                            y: y + 5.0 * scale,
                            width: viewport.width - 6.0 * scale,
                            height: scale,
                        },
                        c.border,
                    );
                    y += 14.0 * scale;
                }
                body.label(
                    Rect {
                        x: viewport.x,
                        y,
                        width: viewport.width,
                        height: 24.0 * scale,
                    },
                    group.title,
                    c.muted,
                );
                y += 30.0 * scale;
                for (label, value) in &group.rows {
                    let lines = wrap_text(value, (value_w / (7.5 * scale)).max(4.0) as usize);
                    body.label(
                        Rect {
                            x: viewport.x,
                            y,
                            width: label_w - 8.0 * scale,
                            height: 22.0 * scale,
                        },
                        *label,
                        c.muted,
                    );
                    for (line, text) in lines.iter().take(3).enumerate() {
                        body.label(
                            Rect {
                                x: viewport.x + label_w,
                                y: y + line as f32 * 20.0 * scale,
                                width: value_w,
                                height: 22.0 * scale,
                            },
                            text,
                            c.text,
                        );
                    }
                    y += (lines.len().clamp(1, 3) as f32 * 20.0 + 8.0) * scale;
                }
            }
        } else {
            body.label(viewport, "Connection details unavailable.", c.muted);
            y += 24.0 * scale;
        }
        let content_h = (y - viewport.y) / scale + self.curl_ui.network_scroll;
        self.curl_ui.network_max = (content_h - viewport.height / scale).max(0.0);
        self.curl_ui.network_scroll = self.curl_ui.network_scroll.min(self.curl_ui.network_max);
        body.clip_to(viewport);
        scene.append(body);
        if self.curl_ui.network_max > 0.0 {
            let thumb = (viewport.height * viewport.height / (content_h * scale)).max(20.0 * scale);
            let y = viewport.y
                + (viewport.height - thumb) * self.curl_ui.network_scroll
                    / self.curl_ui.network_max;
            scene.rounded(
                Rect {
                    x: menu.x + menu.width - 6.0 * scale,
                    y,
                    width: 2.0 * scale,
                    height: thumb,
                },
                scale,
                false,
                c.border,
            );
        }
    }
}
