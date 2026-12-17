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

Cualquier cambio que empeore estas cifras sin un motivo justificado se considera una regresión.
