# Harusaka

Gestor de widgets de escritorio para Windows 11. Extremadamente ligero (RAM y CPU casi nulos), widgets declarativos, código abierto.

## Objetivos no negociables
- Un solo proceso residente (`harusaka.exe`). Presupuesto: 15–25 MB de memoria privada; techo duro de 40 MB con widgets de terceros.
- CPU en reposo ≈ 0 %. Un planificador central con temporizadores; el proceso duerme cuando no hay trabajo.
- Sin WebView ni motor web en el proceso residente. Dibujo por software (Direct2D/DirectWrite).
- Solo Windows 11. No se da soporte a Windows 10.

## Arquitectura
- Núcleo: planificador, proveedores de datos, red y caché, cargador de formato, layout y render, ventanas, bandeja del sistema y vigilante de presupuesto.
- Harusaka Studio (galería y ajustes) es un programa aparte que se abre y se cierra bajo demanda. Puede usar tecnología web porque no es residente.
- Los widgets son archivos `.hwidget` (zip con `widget.json`, `assets/` y `preview.png`). Sin scripts en v0 y sin código nativo de terceros.
- Permisos explícitos por widget (dominios de red). Todo lo demás queda bloqueado.
- Todo widget puede ir pegado al escritorio. Solo los de acción (buscador, notas rápidas) pueden aparecer encima con un atajo.

## Reglas de código
- Rust estable con el toolchain `stable-msvc`. API de Windows con el crate `windows`.
- Prohibido sondear (`loop` + `sleep`). Usar eventos y temporizadores del planificador.
- Redibujar solo las regiones que cambian. Reducir las imágenes al tamaño final al cargarlas.
- Cada dependencia nueva debe justificarse por RAM y tamaño del binario. Preferir WinHTTP del sistema.
- Sin telemetría.
- `cargo fmt` y `cargo clippy` sin avisos antes de cada commit.

## Licencias
- Motor y Studio: GPL-3.0. Formato `.hwidget`, SDK y ejemplos: Apache-2.0, en su propia carpeta con su LICENSE.

## Cómo medir
- Memoria: conjunto de trabajo privado (Administrador de tareas > Detalles) y VMMap. CPU y despertares: Windows Performance Analyzer.

## Mediciones base
Prototipo 0 (reloj HH:MM:ss, ventana con capas, Direct2D por software), build release, 96 ppp, Windows 11, 17-12-2026:
- Conjunto de trabajo privado: 3,4 MB (3.376 KB al arrancar, 3.396 KB a los 3 min, sin crecer).
- CPU en reposo: 0,036 % de un núcleo (unos 762.000 ciclos/s, medido con `QueryProcessCycleTime` durante 60 s).
- Despertares: 1 por segundo (temporizador del reloj).
- Binario: 122 KB.

Prototipo 1 (el mismo reloj descrito en `examples/clock/widget.json`: lector JSON propio, árbol column/row/text, proveedor `time`, planificador central, repintado por región de tinta), build release, 96 ppp, Windows 11, 17-12-2026. Medido a la vez que el P0 en la misma máquina, porque la CPU varía mucho de una tanda a otra (el P0 dio entre 590.000 y 750.000 ciclos/s según la tanda); fiarse solo de ventanas de 5 min y de la comparación en la misma tanda:
- Conjunto de trabajo privado: 3,3–3,4 MB (3.400 KB al arrancar, 3.312 KB a los 5 min; en 10 min, 3.368 → 3.384 KB, sin crecer). El P0 en la misma tanda: 3,2–3,3 MB. Diferencia: +100–170 KB.
- CPU en reposo: 0,035 % de un núcleo (726.000 ciclos/s en 5 min, frente a 624.000 del P0 en la misma tanda: +16 %). Coste del motor genérico por tic: evaluar plantillas, pasada de layout y métricas de tinta del texto que cambia.
- Despertares: el temporizador solo se arma una vez por segundo. Los cambios de contexto totales del proceso son ~11/s, igual que el P0 en la misma tanda (vienen de hilos del sistema, no del reloj).
- Repintado: cada segundo solo el rectángulo de tinta de los segundos.
- Binario: 174,5 KB (178.688 B, +52,5 KB). Reparto: lector JSON ~5 KB, validación ~5 KB, layout y refresco ~10 KB, `std::fs`/`std::path` ~10 KB, resto vista y errores. Sin dependencias nuevas: `serde_json` habría añadido +18,5 KB y 6 crates; `str::parse::<f64>` costaba 17 KB y el formateo de `f32` en mensajes 16,5 KB, y se eliminaron los dos.

Cualquier cambio que empeore estas cifras sin un motivo justificado se considera una regresión.
