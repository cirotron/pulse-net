# TODO & Hoja de Ruta — `pulse-net` (`pnet`)

Lista de tareas pendientes, mejoras técnicas y optimizaciones futuras para **Pulse-Net** (Suite Pulse).

---

## Corto plazo (Calidad y rendimiento)

- [ ] **Re-medir consumo de CPU y tiempo de cuadro en `--release`:** Volver a medir RSS, CPU promedio y ms/cuadro con los hilos async separados, el diff visual mínimo y el cajón de procesos abierto vs. cerrado, y documentar hardware/versiones exactas en [`docs/BENCHMARKS_AND_COMPARISON.md`](docs/BENCHMARKS_AND_COMPARISON.md).
- [ ] **Cache de rasterizado de texto (`ab_glyph`):** Cerca de la mitad del tiempo por cuadro (en `~7–12 ms` en ventana estándar) se va en rasterizar glifos; un caché simple de bitmaps por `(GlyphId, tamaño)` reduciría notablemente el uso de CPU.
- [ ] **Validación real en Wi-Fi AP/hotspot:** Verificar en hardware real con `hostapd` / hotspot de NetworkManager el comportamiento de `operstate` e `iw dev <iface> link` junto a `iw dev <iface> station dump`.

## Mediano plazo (Usabilidad y modelo de red)

- [ ] **Persistencia opcional de preferencias:** Guardar/cargar última escala ISP, tema (`Dark`/`Light`), estilo (`Clásico`/`wmnet`) y escala (`Lineal`/`Log`) en `~/.config/pulse-net/config.toml` (sin sumar dependencias pesadas).
- [ ] **Ponderación asimétrica opcional en Half-Duplex Wi-Fi:** Evaluar mostrar o calcular la utilización agregada ponderada $\frac{\text{RX}}{\text{RX}_{\text{PHY}}} + \frac{\text{TX}}{\text{TX}_{\text{PHY}}}$ cuando `tx bitrate` y `rx bitrate` difieren significativamente.
- [x] **Exportación rápida de snapshot PNG:** Implementada con `S`/`F12` y menú contextual (`tiny-skia` `png-format` en segundo plano).
- [ ] **Exportación de historial a CSV:** Atajo o acción para exportar los últimos 5 minutos de muestras en CSV sin dependencias externas.
- [x] **CI completo (`fmt`, `clippy`, `test`, `MSRV 1.88` y `.desktop`):** Automatizado en [`.github/workflows/ci.yml`](.github/workflows/ci.yml) incluyendo `cargo fmt --check`, `desktop-file-validate assets/pulse-net.desktop` y verificación de Rust `1.88.0`.

## Largo plazo (Plataforma y ecosistema Suite Pulse)

- [ ] **Soporte Wayland nativo (opcional):** Evaluar backend nativo `wayland-client` + `wl_shm` además de X11/XWayland, manteniendo la política de cero GPU 3D.
- [ ] **Soporte de profundidades X11 distintas de 24/32 bpp:** Detectar el formato de píxel del visual X11 en lugar de asumir siempre 4 bytes/píxel en `present_buffer_chunked`.
- [ ] **Telemetría `nl80211` vía netlink puro:** Reemplazar el subproceso `iw` por consultas directas por socket `AF_NETLINK` (`nl80211`) para eliminar la dependencia externa de `iw`.
- [x] **Licencia formal (`LICENSE`):** Publicado bajo licencia dual `MIT OR Apache-2.0` (`LICENSE-MIT` y `LICENSE-APACHE`).
