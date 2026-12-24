# Harusaka

Gestor de widgets de escritorio para Windows 11. Extremadamente ligero (RAM y CPU casi nulos), widgets declarativos, código abierto.

## Por qué existe Harusaka
Hacer que tener un escritorio bonito sea fácil y casi gratis en recursos. Código y formato abiertos: la comunidad crea y comparte, nosotros ponemos las herramientas y los límites que mantienen seguros a todos.

Regla de decisión: ¿esto hace más fácil crear un widget bonito, sin gastar RAM ni CPU?

## Objetivos no negociables
- Un solo proceso residente (`harusaka.exe`). Presupuesto: 15–25 MB de memoria privada; techo duro de 40 MB con widgets de terceros.
  - Excepción: procesos hijo de corta vida para el buscador (`harusaka.exe --list-apps`, `--open-app`, `--open-web`) para instalar paquetes (`--install`, o abrir un `.hwidget` con Harusaka) y para pedir datos de la red (`--fetch`, proveedor `http-json`, , `--pick-place`, la ventana que busca la ciudad de un widget, y `--check-update`, que busca versiones nuevas de Harusaka y de los widgets instalados: la pila TLS de Windows tampoco se descarga; `--check`, que valida un paquete para el catálogo de «Explorar» sin instalarlo; y `--render`, `--save` y `--export`, que dibujan, guardan y empaquetan el borrador del editor de Studio; y `--desk-pack`, `--desk-open`, `--desk-take`, `--desk-wallpaper` y `--desk-thumb`, para compartir escritorios, ver `src/share.rs`). Leer `shell:AppsFolder` y abrir apps carga en el proceso el Shell y el repositorio de apps de la Store, y Windows no descarga esas bibliotecas al cerrar COM (en el residente dejaban +1,8 MB tras el primer uso). Del mismo modo, los iconos de las apps los extrae `--list-apps` a una caché en disco después de entregar la lista, y el zip y el diálogo de archivos solo se cargan en el hijo que instala. El hijo hace una sola cosa, sale y se lleva esa memoria. Nunca queda nada residente aparte de `harusaka.exe`.
  - Los hijos se atienden antes de la detección de instancia única: ni crean ni consultan el mutex. `--open-app` solo abre un identificador que el propio hijo encuentra, igual y entero, en `shell:AppsFolder` (no texto libre ni rutas); `--open-web` solo abre URL `https://` sin espacios ni caracteres de control. `--install` solo descomprime en la carpeta de widgets lo que pasa la lista blanca del formato (ver `docs/hwidget-v1.md` §1) y pide confirmación antes, salvo con `--update` (de Studio) si es una versión más nueva de un widget ya instalado que no pide dominios nuevos. `--fetch` solo pide la URL que declara el `widget.json` de la carpeta indicada, con los ajustes de la copia validados contra su declaración (nunca en el dominio), si ese widget es válido y el dominio está en sus permisos, y solo escribe en su caché. `--pick-place` solo se conecta al buscador de ciudades de Open-Meteo y envía el lugar elegido al residente, que lo valida contra la declaración del widget antes de guardarlo. `--check-update` solo pide a `api.github.com` la última versión publicada de Harusaka y el índice del catálogo de widgets (dos URL fijas; del catálogo solo sigue redirecciones HTTPS a los servidores de archivos de GitHub) y solo escribe `ultima-version.txt` y `catalogo-versiones.json` en su caché. `--check` solo lee el paquete indicado, lo descomprime con las mismas comprobaciones que `--install` en una carpeta temporal propia que borra al acabar, y escribe el resultado en su salida estándar. `--render` solo lee la carpeta indicada y escribe el dibujo en su salida estándar, con valores de muestra y sin conectarse a nada. `--save` solo guarda en la carpeta de widgets uno con `id` `local.…` (los creados en Studio), con las comprobaciones de `--install`, y solo admite los dominios del clima de serie y los de los widgets ya instalados; cualquier otro, solo si el usuario lo permite en una ventana de Windows que lo nombra. `--export` solo escribe el `.hwidget` donde el usuario elige en el diálogo (ver `src/maker.rs`). `--desk-pack` solo escribe el `.hdesk` donde el usuario elige, sin notas, lugares ni zonas. `--desk-open` solo descomprime en la carpeta de Studio lo que pasa la lista blanca de `docs/hdesk-v1.md`, y cada widget con las comprobaciones de `--install`. `--desk-take` instala los que falten de ese archivo sin otra ventana, porque Studio ya enseñó los sitios de internet de cada uno: si un widget pide uno que no está en la lista aceptada, no instala nada; nunca sustituye uno ya instalado. `--desk-wallpaper` solo apunta y pone el fondo de pantalla de un escritorio guardado, y no toca uno animado ni una presentación. `--desk-thumb` solo devuelve ese fondo en pequeño. Cualquier otra cosa se ignora: el hijo no es un lanzador genérico.
- CPU en reposo ≈ 0 %. Un planificador central con temporizadores; el proceso duerme cuando no hay trabajo.
- Sin WebView ni motor web en el proceso residente. Dibujo por software (Direct2D/DirectWrite).
- Solo Windows 11. No se da soporte a Windows 10.

## Arquitectura
- Núcleo: planificador, proveedores de datos, red y caché, cargador de formato, layout y render, ventanas, bandeja del sistema y vigilante de presupuesto.
- Harusaka Studio (galería y ajustes) es un programa aparte que se abre y se cierra bajo demanda. Puede usar tecnología web porque no es residente. Está en `studio/` (`harusaka-studio.exe`, WebView2 con `wry`). No escribe los archivos de Harusaka: pide el estado y envía órdenes al residente con `WM_COPYDATA`, y el residente las valida (ver `src/studio.rs`).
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
- No optimices por debajo de lo necesario: si una medida ya cumple el presupuesto con margen, prioriza claridad, seguridad y mantenimiento, y pasa al siguiente paso.
- Para entrada de terceros (manifiestos, imágenes, red) usa bibliotecas probadas, no código propio.

## Licencias
- Motor y Studio: GPL-3.0. Formato `.hwidget`, SDK y ejemplos: Apache-2.0, en su propia carpeta con su LICENSE.

## Cómo medir
- Memoria: conjunto de trabajo privado (Administrador de tareas > Detalles; contador `Working Set - Private`) y VMMap. Es la cifra de referencia. Los bytes privados (`PrivateMemorySize64`, memoria comprometida) dan unos 2 MB más con la misma carga: no se mezclan, y si se anotan se dice cuál es. CPU y despertares: Windows Performance Analyzer.

## Mediciones base
Prototipo 0 (reloj HH:MM:ss, ventana con capas, Direct2D por software), build release, 96 ppp, Windows 11, 17-12-2026:
- Conjunto de trabajo privado: 3,4 MB (3.376 KB al arrancar, 3.396 KB a los 3 min, sin crecer).
- CPU en reposo: 0,036 % de un núcleo (unos 762.000 ciclos/s, medido con `QueryProcessCycleTime` durante 60 s).
- Despertares: 1 por segundo (temporizador del reloj).
- Binario: 122 KB.

Prototipo 1 (el mismo reloj descrito en `examples/clock/widget.json`, leído con `serde_json`: árbol column/row/text, proveedor `time`, planificador central, repintado por región de tinta), build release, 96 ppp, Windows 11, 17-12-2026. Una medición de 5 min, a la vez que el P0 en la misma máquina (`QueryProcessCycleTime` para la CPU):
- Conjunto de trabajo privado: 3,4 MB (3.440 KB al arrancar, 3.400 KB a los 5 min, sin crecer). El P0 en la misma tanda: 3,3 MB.
- CPU en reposo: 0,037 % de un núcleo (770.000 ciclos/s). El P0 en la misma tanda: 0,035 %.
- Despertares: el temporizador se arma una vez por segundo; el proceso entero hace ~11 cambios de contexto/s, igual que el P0.
- Repintado: cada segundo solo el rectángulo de tinta de los segundos.
- Binario: 198,5 KB (203.264 B).

Prototipo 3 (varios widgets desde `%APPDATA%\Harusaka\widgets`, proveedor `system` compartido, `bar` y `ring`), build release, 96 ppp, Windows 11, 17-12-2026. Mezcla alterna reloj / monitor de sistema (`examples/system`, `every: 2s`):
- Conjunto de trabajo privado a los 60 s: 3.812 KB con 1 widget, 4.572 KB con 3 (2 relojes + 1 monitor), 6.064 KB con 10.
- Coste por widget extra: los «unos 250 KB» ((6.064 − 3.812) / 9) eran la media de la mezcla alterna, y escondían que depende del tipo. Medido por separado el 17-12-2026 (main, conjunto de trabajo privado a los 60 s; 1 reloj: 3.708 KB; 5 relojes: 4.532; 1 reloj + 1 monitor: 4.256; 1 reloj + 4 monitores: 5.144):
  - **Reloj extra: ~206 KB.**
  - **Primer monitor de sistema: ~548 KB** (incluye arrancar el proveedor `system`, que se comparte). **Cada monitor más: ~296 KB.**
  - Con el techo de 40 MB caben muy por encima del máximo de 32 widgets.
- CPU en reposo con 3 widgets (2 relojes + 1 monitor, 5 min): 0,099 % de un núcleo (2,07 M ciclos/s), ~24 cambios de contexto/s. Un reloj solo, en la misma sesión: 0,045 %, igual que el P2.
- Memoria con 3 widgets en 20 min: los bytes privados suben ~360 KB en los 2 primeros minutos y luego se quedan en 7,1–7,3 MB (+216 KB entre el minuto 2 y el 20, a escalones). No es una fuga por tic, pero hay que confirmarlo en una tanda más larga. La tanda de 1 h del P5 repite el patrón (+812 KB a escalones y luego quietos) sin aclararlo: ver el P5.
- Binario: 253,5 KB (259.584 B). Sin dependencias nuevas.
- Lección: compartir un único render target entre ventanas y llamar a `BindDC` en cada repintado subía un reloj de ~0,97 M a ~1,39 M ciclos/s. Cada ventana tiene su render target enlazado una sola vez; fábricas, formatos de texto y trazos sí se comparten.

Prototipo 4 (panel glass con el fondo de escritorio desenfocado: IDesktopWallpaper + WIC a un mapa de 240 × 135, desenfoque de caja 3 × radio 3), build release, 96 ppp, 1920 × 1080, fondo PNG en modo Rellenar, Windows 11, 17-12-2026. 3 widgets (2 relojes + 1 monitor), una tanda antes (main) y otra después, comprobando antes con `Get-Process` que solo había un `harusaka.exe`:
- Conjunto de trabajo privado a los 60 s: 5.144 KB, frente a 4.552 KB en main (**+592 KB**). En bytes privados: 7.224 KB frente a 6.596 KB (+628 KB); esa tanda se anotó primero solo en bytes privados, por eso no cuadraba con los 4.572 KB del P3. Son el mapa (127 KB) y la capa de fondo de cada ventana (ancho × alto × 4: 125 KB por reloj, 208 KB el monitor).
- Coste por widget con glass (mismas configuraciones que en el P3, conjunto de trabajo privado a los 60 s; 1 reloj: 4.176 KB; 5 relojes: 5.352; 1 reloj + 1 monitor: 4.948; 1 reloj + 4 monitores: 6.624): **reloj extra ~294 KB** (+88 sobre main), **primer monitor ~772 KB, cada monitor más ~559 KB** (+263 sobre main). Las diferencias con main son del orden de la capa de fondo de cada tipo (125 y 208 KB). Con 32 monitores, unos 22 MB en total: dentro del techo de 40 MB.
- CPU en 5 min: 2,01 M ciclos/s, frente a 2,86 M en main. Las tandas repetidas del mismo binario oscilan entre 2,0 y 2,9 M: sin cambio apreciable.
- Reconstruir el mapa: ~40 ms, solo al arrancar, al recargar y 500 ms después de un aviso de cambio: el registro (`HKCU\Control Panel\Desktop`, que es lo único que avisa al cambiar el fondo desde Configuración), `WM_SETTINGCHANGE` (`SPI_SETDESKWALLPAPER`, API antigua) o `WM_DISPLAYCHANGE`. Nunca dentro del aviso: COM rechaza llamar al Explorador desde un mensaje enviado por otro proceso.
- Binario: 262,5 KB (268.800 B). Sin dependencias nuevas (características `Win32_System_Com` y `Win32_Graphics_Imaging` del crate `windows`).
- Lecciones (medidas por separado, bytes privados a los 60 s):
  - Dejar COM abierto todo el proceso tras usar WIC mantiene WIC cargado: +1,5 MB. Se abre COM solo mientras se rehace el mapa.
  - Pintar cualquier bitmap con Direct2D por software (pincel de bitmap, escalado o no) cuesta ~1,7 MB. El fondo se compone a mano en la DIB, debajo de lo que pinta Direct2D y solo en la región repintada.

Prototipo 5 (buscador: widget de acción con `action`, `input`, `list` y proveedor `apps`; Alt+Shift+Espacio), build release, 96 ppp, Windows 11, 18-12-2026. 1 reloj + 1 monitor + el buscador:
- **Estas cifras solo valen dentro de su tanda** (la misma sesión y el mismo binario). No se comparan con otras: con 1 reloj + 1 monitor, main marcó 5.424 KB (otra instancia, a los ~5 min) y el P4 de este documento, 4.948 KB. Comparar el P5 con main exige una tanda nueva de los dos.
- Conjunto de trabajo privado con el buscador cerrado, a los 60 s: 5.128 KB. Sin ventana ni lista mientras está cerrado, y el atajo lo vigila Windows (`RegisterHotKey`), así que no se espera coste en reposo; falta confirmarlo contra main en la misma tanda.
- Abierto, con resultados: 6.536 KB (+1,4 MB, solo mientras está abierto).
- Tras usarlo 5 veces y cerrarlo: 5.880 KB (+750 KB que se quedan, sin crecer entre usos). Son las bibliotecas de entrada de texto de Windows (`MSCTF`, `textinputframework`), que se cargan al dar el foco del teclado a la ventana y hacen falta para escribir (también con IME).
- Leer las apps: 209 ms en un proceso hijo (144 apps).
- Binario: 394 KB (403.456 B). Sin dependencias nuevas (característica `Win32_UI_Input_KeyboardAndMouse` del crate `windows`). El P4 pesaba 262,5 KB: la mayor parte del aumento es `std::process`, que lanza los procesos hijo (~90 KB).
- Lección: leer `shell:AppsFolder` y abrir apps con `ShellExecute` carga el Shell y el repositorio de apps de la Store (`StateRepository`, `appresolver`…), y Windows no los descarga al cerrar COM: el proceso residente se quedaba en +1,8 MB tras el primer uso. Ahora lo hacen procesos hijo de corta vida (ver la excepción en «Objetivos no negociables»).
- Tanda comparativa, 18-12-2026 (i7-14700F, misma sesión, un binario detrás de otro, sin nada más en marcha, cada uno con su carpeta de widgets pasada por argumento): el binario anterior al P5 (`8ba4792`) frente al P5 con el aviso de segunda copia (`a5adc69`). 1 reloj + 1 monitor, más el buscador cerrado en el P5:
  - Conjunto de trabajo privado a los 60 s: 4.944 KB antes, 4.872 KB con el P5. **Con el buscador cerrado no hay coste**, ahora sí comparado en la misma tanda.
  - CPU en reposo, 5 min (`QueryProcessCycleTime`): 1,61 M ciclos/s antes; 1,52 M con el P5 cerrado; 1,48 M tras 20 usos. Sin cambio. El % de `TotalProcessorTime` da 0,12–0,22 %, por encima del umbral incluso con el binario anterior: va a saltos de 15,6 ms y no sirve con cargas tan bajas. La referencia son los ciclos.
  - Tras 20 usos seguidos (abrir, escribir, Esc), no queda ninguna ventana del buscador. Conjunto de trabajo privado: 4.768 KB, igual que cerrado. Bytes privados: 8.452 KB frente a 6.884 KB (+1,5 MB comprometidos que no están en uso: las bibliotecas de entrada de texto). En la tanda de 5 usos quedaban +750 KB en el conjunto de trabajo; aquí no se ven.
  - A los 5 min, el conjunto de trabajo privado baja solo (3.504 KB con el P5 cerrado): Windows recorta las páginas que el proceso no toca. Por eso se compara a los 60 s.
  - Atajo ya registrado por otro proceso: avisa «Un widget se cargó, pero con un problema» y lo demás sigue funcionando.
- Prueba larga, 1 h (P5 `a5adc69`, 2 relojes + 1 monitor + buscador cerrado, una muestra cada 5 min; durante 5 min de esa hora se compiló otra cosa):
  - Conjunto de trabajo privado: 5.356 KB en el minuto 1; desde el minuto 16, entre 2.564 y 3.012 KB, por el recorte de Windows. No crece.
  - Bytes privados: 7.416 → 8.228 KB (+812 KB), a escalones (+170 KB hasta el minuto 6, +60 en el 16, +60 en el 31, +200 en el 41, +270 en el 46) y quietos en los últimos 15 min (8.256 → 8.228). Handles estables en 219.
  - CPU media: 1,90 M ciclos/s (el P3 con la misma mezcla: 2,07 M).
  - **Resuelta el 23-12-2026: es fragmentación, no una fuga (ver la prueba de 3 h, al final).** Lo que se escribió entonces: no se puede afirmar ni descartar una fuga. El patrón a escalones es el mismo que en el P3 y coincide con un montón que crece por fragmentación y se estabiliza, pero 1 h no basta. El recorte del conjunto de trabajo no lo descarta: las páginas de una fuga tampoco se tocan. Ver `docs/PROXIMOS-PASOS.md`.
- Sin medir todavía: monitor donde aparece el panel y escalado 125/150 %.

Prototipo 6 (instalar paquetes `.hwidget`: crate `zip`, proceso hijo `--install`, «Instalar widget…» en la bandeja), build release, 96 ppp, Windows 11, 18-12-2026. Tanda alterna main (`c3c79f4`, mismo código que el P5) / P6, 1 reloj + 1 monitor, conjunto de trabajo privado a los 60 s:
- main: 4.956 y 5.088 KB; P6: 4.852 y 4.900 KB. Los mismos 40 módulos cargados. **El residente no cambia**: el zip solo se abre en el hijo.
- Tras instalar 2 paquetes con el residente en marcha: 4.860 → 4.892 KB, sin módulos nuevos. El residente recarga y registra el atajo de un widget de acción recién instalado.
- Binario: 533,5 KB (546.304 B), +141 KB sobre el P5, casi todo el crate `zip` (medido antes en +137 KB). Dependencias nuevas: `zip` 9 sin funciones por defecto (solo `deflate-flate2`) y `flate2` con `rust_backend` (`miniz_oxide`, Rust puro). Arrastran `crc32fast`, `indexmap`, `typed-path`, `getrandom`, `zeroize` y `memchr`.
- Lección: `Compress-Archive` de Windows PowerShell 5.1 escribe `\` como separador en el zip. Se acepta como `/`; cada parte del nombre pasa igual por la lista blanca.

Mejoras del buscador (cursor y edición, alto ajustado a los resultados, apps recientes, iconos, Ctrl+V), build release, 96 ppp, Windows 11, 18-12-2026. Tanda alterna main (`cc09c4b`) / rama, 1 reloj + 1 monitor + buscador, conjunto de trabajo privado; buscador abierto con «mi» (8 filas, con iconos en la rama):
- Cerrado a los 60 s: main 4.972 y 4.760 KB; rama 4.920 y 5.020 KB. Abierto: main 6.352 y 6.424; rama 6.328 y 6.376. Tras 5 usos: main 5.700 y 5.596; rama 5.704 y 6.004 (5.488 con Ctrl+V en cada uso). **Sin coste medible.** Los mismos módulos que main tras usarlo.
- Iconos: el hijo crea la caché (143 iconos de 24 px, 337 KB en disco) en 2,75 s la primera vez, en segundo plano; con la caché al día, el hijo tarda lo mismo que antes (~350 ms). El residente lee solo los iconos visibles (~2,3 KB cada uno).
- Binario: 558,5 KB (571.904 B), +25,6 KB sobre el P6. Sin dependencias nuevas (características `Win32_System_DataExchange`, `Win32_System_Memory` y `Win32_System_Ole` del crate `windows`, para el portapapeles).
- Lección: al aislar una prueba cambiando `LOCALAPPDATA`, `shell:AppsFolder` lista solo 37 de 144 apps (las de la Store dependen de esa carpeta). Las pruebas del buscador usan el `LOCALAPPDATA` real.

Glass con fondos animados (Wallpaper Engine, Lively…: captura de la pantalla reducida al mapa, con las ventanas propias excluidas), build release, 96 ppp, Windows 11 24H2, Wallpaper Engine con un vídeo, 18-12-2026. Tanda alterna main (`853128d`) / rama, 1 reloj + 1 monitor, ventanas abiertas encima (el uso normal):
- Conjunto de trabajo privado a los 60 s: main 6.192 (con 50 módulos) y 4.872 KB; rama 4.756 y 4.300 KB. **Sin coste**; algo menos, porque con un fondo animado no se lee la imagen de Windows (sin WIC).
- CPU en 2 min (`QueryProcessCycleTime`): main 2,21 y 1,47 M ciclos/s; rama 2,05 y 2,22 M. Sin cambio (dentro de la oscilación habitual de 1,5–2,9 M).
- Coste de cada intento: con algo encima de los widgets, < 1 ms (recorrer el orden de ventanas), una vez por minuto. Captura: ~17 ms (`StretchBlt` de la pantalla a 240 × 135 en modo HALFTONE) más el desenfoque; 3 al mostrarse el escritorio y 1 por minuto mientras se ve.
- Binario: 580.096 B (+8 KB). Sin dependencias nuevas (características `Win32_Graphics_Dwm` y `Win32_UI_Accessibility` del crate `windows`).
- Lecciones: `PrintWindow` sobre la ventana de Wallpaper Engine da negro (dibuja con la GPU). `WDA_EXCLUDEFROMCAPTURE` funciona con ventanas con capas y se aplica tras un `DwmFlush` (~3 ms). Hay apps (p. ej. hechas con Tauri) con una ventana invisible, «siempre encima» y a pantalla completa, que siempre «tapa»: se ignoran esas si no son la ventana activa.

Varias copias del mismo widget (`escritorio.json`, arrastrar para mover, menú con clic derecho), build release, 96 ppp, Windows 11, 18-12-2026. Tanda alterna main (`b459494`) / rama, 1 reloj + 1 monitor, conjunto de trabajo privado a los 60 s:
- main 4.504 y 4.540 KB; rama 4.676 y 4.328 KB. **Sin coste.** CPU en 1 min: main 2,44 y 2,15 M ciclos/s; rama 2,14 y 2,34 M. Sin cambio.
- Cada copia es una ventana más: cuesta lo que un widget extra del mismo tipo (ver el P3 y el P4); el `widget.json` leído se comparte entre copias.
- Binario: 600.576 B (+20 KB). Sin dependencias nuevas.
- Lección: `UpdateLayeredWindowIndirect` con `pptDst` vuelve a colocar la ventana en cada repintado; para poder arrastrarla se llama sin posición, y la posición propia solo sirve para recortar el fondo del glass.

Detalles de las copias (pegar a bordes y widgets al arrastrar, «Bloquear posición», quitar widgets desde la bandeja), build release, 96 ppp, Windows 11, 19-12-2026. Tanda alterna main (`40fa227`) / rama, 1 reloj + 1 monitor, conjunto de trabajo privado a los 60 s:
- main 4.444 y 4.516 KB; rama 4.516 y 4.296 KB. **Sin coste.** CPU (segundos 5 a 60): main 1,31 y 1,49 M ciclos/s; rama 1,54 y 1,32 M. Sin cambio.
- Binario: 605.696 B (+5 KB). Sin dependencias nuevas.
- Lección: los clics simulados (`SetCursorPos` + `mouse_event`) no sirven para probar los widgets con ventanas abiertas: están al fondo y el clic cae en la ventana de encima. El ajuste se prueba con pruebas unitarias (`desk::snap`) y a mano, con el escritorio a la vista.

Detalles del buscador (seleccionar y copiar texto, quitar de recientes, iconos en la primera apertura), build release, 96 ppp, Windows 11, 19-12-2026. Tanda alterna main (`9c812c5`) / rama, 1 reloj + 1 monitor, buscador cerrado, conjunto de trabajo privado a los 60 s:
- main 4.536 y 4.544 KB; rama 4.484 y 4.336 KB. **Sin coste.** CPU (segundos 5 a 60): main 1,94 y 2,09 M ciclos/s; rama 2,16 y 1,97 M. Sin cambio.
- Binario: 610.816 B (+4,6 KB). Sin dependencias nuevas.
- Lecciones: `cargo test` y `cargo clippy` no rehacen el ejecutable release: antes de probar o medir, `cargo build --release`. Las pulsaciones simuladas solo se envían si la ventana activa es el buscador: con un juego a pantalla completa delante, el buscador no recibe el foco.

Glass animado con la última captura guardada en disco, build release, 96 ppp, Windows 11, Wallpaper Engine, ventanas encima de los widgets (el caso del arranque), 19-12-2026. Tanda alterna main (`7a51e0b`) / rama, 1 reloj + 1 monitor, conjunto de trabajo privado a los 60 s:
- main 4.360 y 4.412 KB; rama 5.288 y 4.888 KB (+0,5–0,9 MB). No es una regresión: main, tapado, no puede capturar y no tiene mapa (panel liso); la rama carga la captura guardada (127 KB) y la capa de fondo de cada ventana (125 KB el reloj, 208 KB el monitor), el coste del glass ya medido en el P4, que main paga igual en cuanto captura. CPU: main 1,32 y 1,39 M ciclos/s; rama 2,60 y 1,57 M, dentro de la oscilación habitual.
- Archivo: 129.628 B a 1920 × 1080. Binario: 613.888 B (+3 KB). Sin dependencias nuevas.

Proveedor de red `http-json` (proceso hijo `--fetch` con WinHTTP, caché en disco, permisos por dominio; ejemplo del clima con Open-Meteo), build release, 96 ppp, Windows 11, 19-12-2026. Tanda alterna main (`d431710`) / rama, conjunto de trabajo privado a los 60 s; con el clima, sin caché, para que el hijo pida al arrancar:
- 1 reloj + 1 monitor: main 5.264 y 4.988 KB; rama 5.048 y 5.084 KB. **Sin coste para quien no usa la red.** CPU (segundos 5 a 60): main 3,24 y 3,39 M ciclos/s; rama 3,09 y 3,27 M. Sin cambio (las dos, más altas que otros días en la misma máquina).
- 1 reloj + 1 monitor + el clima: 5.580 y 5.592 KB (**+520 KB**), lo que cuesta un widget más con glass de 260 × 200 (ver el P4). CPU: 3,33 y 3,25 M ciclos/s. La caché se escribió en todos los intentos.
- Cada petición: ~1,1 s en el hijo (Open-Meteo, ~1 KB de respuesta), una vez cada `every` (15 min en el ejemplo).
- Binario: 675.328 B (+61 KB). Sin dependencias nuevas (característica `Win32_Networking_WinHttp` del crate `windows`).
- Lecciones:
  - El crate `windows` enlaza `winhttp.dll` en la tabla de importación, y el residente la cargaba al arrancar sin llamarla nunca (41 módulos frente a 40). Con `/DELAYLOAD:winhttp.dll` (`build.rs`) solo la carga el hijo; las cifras de arriba son de antes de ese cambio, que solo puede quitar.
  - Con `WINHTTP_OPTION_DECOMPRESSION`, `WinHttpQueryDataAvailable` fallaba con `E_ABORT` tras un 200. Sin pedir compresión funciona, y el límite de 256 KB se aplica a lo que de verdad llega.

Ajustes por copia (`settings`: `place` y `choice`; guardados en `escritorio.json`; en el menú del widget, los `choice` como submenú y los `place` con «Ciudad…»), build release, 96 ppp, Windows 11, 19-12-2026. Tanda alterna main (`fd316c9`) / rama, conjunto de trabajo privado a los 60 s:
- 1 reloj + 1 monitor: main 5.040 y 5.096 KB; rama 5.252 y 5.244 KB (+0,2 MB, por debajo del umbral; esos widgets no usan ajustes). CPU (segundos 5 a 60): main 3,12 y 2,93 M ciclos/s; rama 3,49 y 3,06 M.
- 1 reloj + 1 monitor + el clima con ajustes: 5.952 y 5.652 KB (en el PR anterior, 5.580 y 5.592). CPU: 3,69 y 3,69 M ciclos/s (el umbral, 0,1 % de un núcleo, son unos 5 M a la frecuencia de este equipo).
- Binario: 717.312 B (+42 KB). Sin dependencias nuevas.
- Probado con dos copias del clima a la vez (Madrid en °C, Lima en °F): cada una con su URL, su petición y su caché.
- Con «Ciudad…» (proceso hijo `--pick-place` y manifiesto de Common Controls 6), otra tanda alterna main (`fd316c9`) / rama, 1 reloj + 1 monitor: main 4.920 y 4.944 KB; rama 4.648 y 4.752 KB; con el clima, 5.232 y 5.112 KB. CPU: main 1,49 y 1,53 M ciclos/s; rama 1,69 y 1,58 M; con el clima, 1,59 y 1,47 M. Los mismos 40 módulos: **el manifiesto no cuesta nada al residente**. Binario: 745.472 B (+28 KB sobre la tanda anterior).

Harusaka Studio, primera versión (programa aparte `harusaka-studio.exe` con WebView2; Galería, Mis widgets con el escritorio en miniatura y Ajustes; «Abrir Harusaka Studio» en la bandeja), build release, 96 ppp, Windows 11, 19-12-2026:
- Residente, tanda alterna main (`b9afccc`) / rama con Studio cerrado, 1 reloj + 1 monitor, conjunto de trabajo privado a los 60 s: main 4.752 y 4.908 KB; rama 4.804 y 4.704 KB; con el clima, 5.312 y 5.244 KB. CPU: main 1,54 y 1,56 M ciclos/s; rama 1,50 y 1,46 M. Los mismos 40 módulos. **Con Studio cerrado no hay coste.**
- Studio abierto: ~91 MB de conjunto de trabajo privado entre 7 procesos (Studio y los de WebView2), solo mientras está abierto. Al cerrarlo no queda ninguno.
- Binarios: `harusaka.exe` 773.632 B (+28 KB: protocolo con Studio y las vistas previas del reloj y el buscador, que ahora se crean con la carpeta); `harusaka-studio.exe` 481.792 B. Dependencias nuevas solo en Studio: `wry` 0.58 (sin funciones por defecto, solo `os-webview`) y `raw-window-handle`. El residente activa `preserve_order` de `serde_json` (usa `indexmap`, que ya traía `zip`): las opciones de un ajuste salen en el orden del autor.
- Lecciones:
  - `serde_json` sin `preserve_order` ordena las claves: «°F · mph» salía antes que «°C · km/h».
  - Con la política de seguridad de la página (`style-src 'self'`), los atributos `style=""` no se aplican: los estilos van en `style.css` y las posiciones se ponen desde JS (`element.style`).

Menús emergentes siempre oscuros (bandeja y clic derecho en un widget; `SetPreferredAppMode` y `FlushMenuThemes` de `uxtheme.dll` por ordinal), build release, 96 ppp, Windows 11, 21-12-2026. Tanda alterna 0.8.0 instalada / rama, con los widgets del usuario, conjunto de trabajo privado a los 60 s:
- 0.8.0: 6.016 y 5.804 KB; rama: 5.768 y 5.792 KB. Los mismos 40 módulos (`uxtheme.dll` ya estaba cargada). **Sin coste.** CPU (segundos 5 a 60): 0.8.0 2,01 y 2,28 M ciclos/s; rama 2,14 y 2,03 M.
- Binario: 904.704 B. Sin dependencias ni características nuevas.

Logo (cuatro pétalos en la bandeja, con colores más profundos si la barra de tareas es clara; mismo dibujo en el `.ico` y el instalador), build release, 96 ppp, Windows 11, 21-12-2026. Tanda alterna 0.8.0 instalada / rama, con los widgets del usuario, conjunto de trabajo privado a los 60 s:
- 0.8.0: 5.820 y 5.820 KB; rama: 5.600 y 5.724 KB. Los mismos 40 módulos. **Sin coste.** CPU (segundos 5 a 60): 0.8.0 3,47 y 2,93 M ciclos/s; rama 2,83 y 3,04 M.
- Binario: 908.288 B (+3,5 KB: el `.ico` lleva ahora la imagen de 256 px, en PNG). Sin dependencias nuevas; el PNG lo escribe la prueba `write_icon` con `flate2`, que ya estaba.

Transparencia del fondo (`fondo` por copia en `escritorio.json`, «Aplicar a todos» y «Sincronizar» en Studio), build release, 96 ppp, Windows 11, 21-12-2026. Tanda alterna 0.9.0 instalada / rama, con los widgets del usuario (fondo al 100 %), conjunto de trabajo privado a los 60 s:
- 0.9.0: 5.700 y 5.868 KB; rama: 5.700 y 5.672 KB. Los mismos 40 módulos. **Sin coste.** CPU (segundos 5 a 60): 0.9.0 1,98 y 1,88 M ciclos/s; rama 1,97 y 2,02 M.
- Cambiar el fondo repinta solo la copia (o todas, con «Aplicar a todos» o «Sincronizar») y rehace su capa de fondo: sin recargar. Con el fondo a 0 no se guarda la capa desenfocada.
- Binario: 911.360 B (+3 KB). Sin dependencias nuevas.
- Lección: un píxel con alfa 0 de una ventana con capas no recibe clics. Con el fondo a 0, el tinte se queda en un alfa de 2/255: no se ve y el widget se sigue pudiendo arrastrar y abrir su menú.

Color de Harusaka (`color` en `escritorio.json`, gama de 8 y personalizado en Studio > Ajustes), build release, 96 ppp, Windows 11, 21-12-2026. Tanda alterna 0.9.0 instalada / rama (con la transparencia), con los widgets del usuario, conjunto de trabajo privado a los 60 s:
- 0.9.0: 5.640 y 5.800 KB; rama: 5.888 y 5.748 KB. Los mismos 40 módulos. **Sin coste.** CPU (segundos 5 a 60): 0.9.0 2,01 y 1,85 M ciclos/s; rama 1,97 y 2,11 M.
- Cambiar el color cambia el pincel de cada ventana (`SetColor`) y las repinta, sin recargar. Binario: 912.896 B (+1,5 KB sobre la transparencia). Sin dependencias nuevas.

Colores con nombre y condiciones (`color` en `text`, `bar` y `ring`: `accent`, `good`, `warn`, `bad`, `muted`, o reglas `above`/`below` sobre un campo), build release, 96 ppp, Windows 11, 21-12-2026. Tanda alterna main (`1c8169e`) / rama, con los widgets del usuario, conjunto de trabajo privado a los 60 s:
- main: 5.852 y 5.816 KB; rama: 5.868 y 5.956 KB. Los mismos 40 módulos. **Sin coste.** CPU (segundos 5 a 60): main 2,79 y 2,83 M ciclos/s; rama 2,77 y 2,81 M.
- Cada ventana crea 3 pinceles más (`good`, `warn`, `bad`); el color de un nodo se recalcula solo cuando cambia el campo que mira. Binario: 921.088 B (+7 KB). Sin dependencias nuevas.
- Lección: para medir, cada binario va en su carpeta con el nombre `harusaka.exe`. Con otro nombre (`harusaka-main.exe`), el script de medición no lo cierra entre tandas y la copia siguiente se queda en el aviso de segunda copia (1,5 MB, 35 módulos): cifras falsas.

Imágenes (`image`: PNG de `assets/` con el crate `png`, reducido al tamaño final al leerlo y compuesto a mano en la DIB; `src` con campos; teñido con `color`), build release, 96 ppp, Windows 11, 21-12-2026. Tanda alterna main (`2a1238e`) / rama, con los widgets del usuario (ninguno con imágenes), conjunto de trabajo privado a los 60 s:
- main: 5.872 y 5.660 KB; rama: 5.868 y 6.320 KB. Los mismos 40 módulos. Sin coste por encima del umbral (la segunda tanda de la rama, +0,3 MB sobre la media de main, con la CPU también más alta en esa tanda: ruido). CPU (segundos 5 a 60): main 2,14 y 2,05 M ciclos/s; rama 2,01 y 3,11 M.
- La rama con una copia de los widgets del usuario, sin y con un widget de 260 × 150 con dos imágenes (un sol de 56 px a color y una gota de 20 px teñida): sin, 5.824 KB (la primera tanda, 6.384 KB con 48 módulos y 4,6 M ciclos/s, era la primera vez que se abría esa carpeta: descartada); con, 6.244 y 6.268 KB (**+0,4 MB**: lo que cuesta un widget más con glass, ver el P4; los píxeles de las dos imágenes son unos 14 KB). Los mismos 40 módulos: leer PNG no carga nada de Windows.
- Binario: 1.006.592 B (**+85 KB**: el crate `png`, que trae su propia copia de `miniz_oxide`). Dependencia nueva: `png` 0.18 sin funciones por defecto (arrastra `fdeflate`, `bitflags` y `simd-adler32`).

Batería y red en el proveedor `system` (`battery`, `battery_min`, `plugged`, `charging` con `GetSystemPowerStatus`; `net_down` y `net_up` con `GetIfTable2`; solo se lee lo que usa algún widget, e `iphlpapi.dll` va en carga diferida), build release, 96 ppp, Windows 11, 21-12-2026. Tanda alterna main (`ea34c26`) / rama, con los widgets del usuario (ninguno con batería ni red), conjunto de trabajo privado a los 60 s:
- main: 5.860 y 4.716 KB; rama: 5.792 y 5.764 KB. Los mismos 40 módulos, sin `iphlpapi.dll`. **Sin coste.** CPU (segundos 5 a 60): main 2,22 y 2,28 M ciclos/s; rama 2,12 y 2,12 M.
- La rama con una copia de los widgets del usuario, sin y con un widget de 260 × 120 que muestra la red y la batería (`every: 2s`): sin, 5.760 y 5.900 KB, 40 módulos; con, 6.252 y 6.364 KB (**+0,5 MB**: un widget más con glass, ver el P4, y `iphlpapi.dll` con una dependencia, 42 módulos). CPU: sin, 2,42 y 2,55 M ciclos/s; con, 3,29 y 2,91 M (+0,4–0,9 M: leer las interfaces y repintar el texto de la red cada 2 s; muy por debajo del umbral, ~5 M).
- Binario: 1.008.640 B (+2 KB). Sin dependencias nuevas (características `Win32_NetworkManagement_IpHelper`, `Win32_NetworkManagement_Ndis`, `Win32_Networking_WinSock` y `Win32_System_Power` del crate `windows`).

Cuadrícula y calendario (`grid`, `calendar`, campos de fecha en `time`; ejemplo `examples/calendar`), build release, 96 ppp, Windows 11, 21-12-2026. Tanda alterna main (`16f8bc0`) / rama, con los widgets del usuario, conjunto de trabajo privado a los 60 s:
- main: 5.784 y 5.684 KB; rama: 5.668 y 5.628 KB. Los mismos 40 módulos. **Sin coste.** CPU (segundos 5 a 60): main 2,27 y 2,51 M ciclos/s; rama 2,55 y 2,36 M.
- La rama con una copia de los widgets del usuario, sin y con el calendario de ejemplo (260 × 250, `every: 1m`): sin, 5.988 y 5.916 KB; con, 6.576 y 6.408 KB (**+0,5 MB**: un widget más con glass, ver el P4, con una capa de fondo de 254 KB). Los mismos 40 módulos. CPU: sin, 2,47 y 2,94 M ciclos/s; con, 3,07 y 3,18 M (dentro de la oscilación habitual: el calendario solo se repinta al cambiar el día).
- Los textos del calendario se crean al pintar (49 layouts de DirectWrite), sin guardarlos: solo se pinta al cambiar el día o al repintar la ventana entera.
- Binario: 1.024.512 B (+16 KB). Sin dependencias ni características nuevas.

Gráficas pequeñas (`sparkline`: últimos valores de un campo de `system`, un punto por lectura), build release, 96 ppp, Windows 11, 21-12-2026. Tanda alterna main (`76d6de2`) / rama, con los widgets del usuario (ninguno con gráficas), conjunto de trabajo privado a los 60 s:
- main: 5.888 y 5.672 KB; rama: 5.904 y 5.984 KB. Los mismos 40 módulos. **Sin coste.** CPU (segundos 5 a 60): main 3,02 y 2,71 M ciclos/s; rama 2,72 y 2,21 M.
- La rama con una copia de los widgets del usuario, sin y con un widget de 260 × 150 con dos gráficas (CPU de 40 puntos y red de 30, `every: 2s`): sin, 6.080 y 5.768 KB; con, 6.612 y 6.512 KB (**+0,6 MB**: un widget más con glass, ver el P4, e `iphlpapi.dll` por la red, 42 módulos). CPU: sin, 2,51 y 2,20 M ciclos/s; con, 3,30 y 3,31 M (+0,8–1,1 M: las dos gráficas se repintan en cada lectura, cada 2 s, con sus geometrías nuevas, más leer la red; por debajo del umbral, ~5 M).
- Binario: 1.032.192 B (+7,5 KB). Sin dependencias ni características nuevas.

Música (proveedor `media`: `GlobalSystemMediaTransportControlsSessionManager` de WinRT, por eventos, con `CoIncrementMTAUsage` en vez de inicializar COM en el hilo principal), build release, 96 ppp, Windows 11, 21-12-2026, con música sonando en el navegador. Antes de escribirlo, un programa aparte: leer la sesión carga 9 bibliotecas compartidas de Windows (`Windows.Media.MediaControl.dll`, `wintypes.dll`, `OneCoreUAPCommonProxyStub.dll`…) sin cambiar su conjunto de trabajo privado (1.200 KB antes y después). Tanda alterna main (`66825cd`) / rama, con los widgets del usuario (ninguno con música), conjunto de trabajo privado a los 60 s:
- main: 5.844 y 5.688 KB; rama: 5.840 y 5.828 KB. Los mismos 40 módulos. **Sin coste.** CPU (segundos 5 a 60): main 2,31 y 2,11 M ciclos/s; rama 2,44 y 2,47 M.
- La rama con una copia de los widgets del usuario, sin y con un widget de 300 × 110 con el título, el artista y el estado: sin, 5.888 y 5.508 KB (7.716–8.288 KB comprometidos), 40 módulos; con, 6.376 y 6.492 KB (8.796–8.976 KB comprometidos), 45 módulos (**+0,5–1,0 MB**: un widget más con glass, ver el P4, y lo que WinRT reserva para la sesión). CPU: sin, 2,17 y 2,15 M ciclos/s; con, 2,21 y 2,50 M: **sin cambio**, solo se lee cuando Windows avisa.
- Probado a mano por el usuario: al cambiar de canción y al pausar, el widget cambia al momento.
- Binario: 1.044.480 B (+12 KB). Sin dependencias nuevas (características `Foundation` y `Media_Control` del crate `windows`; la única importación nueva es `api-ms-win-core-winrt-l1-1-0.dll`, que Windows resuelve con `combase.dll`, ya cargada).

Botones (`button`: pausa, siguiente y anterior de la música; ejemplo `examples/music`), build release, 96 ppp, Windows 11, 22-12-2026. Tanda alterna 0.11.0 instalada / rama, con una copia de los widgets del usuario (5, ninguno con botones), conjunto de trabajo privado a los 60 s:
- 0.11.0: 6.168 y 6.196 KB; rama: 6.304 y 6.200 KB. Los mismos 40 módulos. **Sin coste.** CPU (segundos 5 a 60): 0.11.0 2,16 y 2,07 M ciclos/s; rama 2,16 y 1,91 M.
- La rama con el widget «Música» además (300 × 160, sin nada sonando; una sola tanda): 6.972 KB, 44 módulos (**+0,7 MB**: un widget más con glass, ver el P4, y lo que WinRT reserva para la sesión). CPU: 2,34 M ciclos/s.
- Probado a mano por el usuario, con webs de música y con YouTube.
- Binario: 1.052.672 B (+10 KB sobre la 0.11.0). Sin dependencias ni características nuevas.
- Lección: con YouTube en el navegador, `TryTogglePlayPauseAsync` no pausaba; `TryPauseAsync` y `TryPlayAsync`, sí. Se envía la orden concreta según el estado, y la combinada solo si la app no admite la concreta.

Estilos del buscador (`buscador` en `escritorio.json`: lista, cuadrícula con iconos de 40 px o mixto; se elige en Studio) y ejemplo «Sistema» nuevo, build release, 96 ppp, Windows 11, 22-12-2026. Tanda alterna 0.12.0 instalada / rama, con una copia de los widgets del usuario (6 y el buscador cerrado), conjunto de trabajo privado a los 60 s:
- 0.12.0: 7.200 y 5.664 KB; rama: 7.096 y 7.136 KB. Los mismos 44 módulos. Sin coste claro: la primera pareja coincide y el 5.664 es una bajada suelta. CPU (segundos 5 a 60): 0.12.0 1,87 y 1,95 M ciclos/s; rama 2,03 y 2,07 M.
- La rama con el «Sistema» nuevo (300 × 260, con gráfica y red) en vez del anterior (una sola tanda): 7.868 KB, 46 módulos (**+0,8 MB**: una ventana más grande e `iphlpapi.dll` por la red). CPU: 2,67 M ciclos/s.
- Sin medir: el buscador abierto en cuadrícula (los iconos de 40 px son 6,4 KB cada uno, y se ven 10 como mucho).
- Binario: 1.061.376 B (+9 KB). Sin dependencias ni características nuevas.

Notas y tonos (componente `note` con su editor, panel claro u oscuro por copia, «Fondo» en el menú del widget; ejemplo `examples/notes`), build release, 96 ppp, Windows 11, 22-12-2026. Tanda alterna main (`df7df76`) / rama, con una copia de los widgets del usuario (ninguno con notas), conjunto de trabajo privado a los 60 s:
- main: 8.364 y 7.616 KB; rama: 7.600 y 7.692 KB. Los mismos 46 módulos. **Sin coste.** CPU (segundos 5 a 60): main 2,46 y 2,13 M ciclos/s; rama 2,33 y 2,42 M.
- La rama con el widget de notas además, y todos los paneles en claro (una sola tanda): 8.692 KB, 46 módulos (+1,0 MB sobre la media de la rama; un widget más con glass son unos 0,5, ver el P4, y el resto está sin separar: puede ser oscilación, main dio 8.364 en una tanda). CPU: 2,21 M ciclos/s, sin cambio: una nota no se repinta sola.
- El editor (otra tanda, una sola vez; a los 30 s y no a los 60): 8.656 KB antes de abrirlo, 8.372 KB abierto y 8.532 KB tras 5 usos, sin quedar su ventana. No se ve coste en el conjunto de trabajo; quedan cargadas 4 bibliotecas más (46 → 50 módulos).
- Binario: 1.095.680 B (+34 KB). Sin dependencias nuevas.
- Lección: `PrintWindow` sobre el editor da a veces el campo de texto vacío aunque en pantalla se vea. Para comprobarlo, copiar de la pantalla el rectángulo de la ventana.

Fondo de color (`panel` por copia en `escritorio.json`), build release, 96 ppp, Windows 11, Wallpaper Engine, 23-12-2026. Tres copias a la vez, dos rondas con el orden de arranque invertido, con una copia de los widgets del usuario (7 y el buscador cerrado; los binarios, compilados aparte sin la instancia única), conjunto de trabajo privado a los 60 s:
- Con cristal: 0.14.0, 7.904 y 8.264 KB; rama, 8.264 y 8.140 KB. Los mismos 47 módulos. **Sin coste.** CPU (segundos 5 a 60): 0.14.0 2,68 y 2,57 M ciclos/s; rama 2,87 y 2,29 M.
- La rama con los 7 en color liso: 6.576 y 6.656 KB (**−1,6 MB** frente al cristal: no se guarda la capa de fondo de cada ventana). CPU: 2,46 y 2,24 M ciclos/s.
- En bytes privados, 10.380–10.784 KB con cristal: la cifra de 11,5 MB que se anotó ese día en `docs/PROXIMOS-PASOS.md` encaja con los bytes privados, no con el conjunto de trabajo privado.
- Binario: 1.100.288 B. Studio: 686.080 B, con los dibujos del mejiro. Sin dependencias nuevas.

Prueba de 3 h y diagnóstico del montón (build release, 96 ppp, Windows 11, Wallpaper Engine, 23-12-2026), que responden a la pregunta abierta del P5:
- 2 relojes + 1 monitor (código del commit `7f07621`, compilado aparte sin la instancia única), 180 min. Conjunto de trabajo privado: 4.828 KB en el minuto 1 y 4.272 en el 180 (entre 3.512 y 5.952). Bytes privados: 6.676 → 11.376 (1 h) → 13.004 (2 h) → 13.416 KB (3 h; +116 KB en los últimos 40 min). Handles 200–202 y GDI 19, estables. CPU media: 2,50 M ciclos/s.
- El Harusaka instalado del usuario, en uso normal a la vez: bytes privados de 11.988 a 19.040 KB, quietos los últimos 75 min; conjunto de trabajo privado, 5.528 KB al final, con un máximo de 10.872.
- Diagnóstico: cuatro copias del código de la 0.15.0 que recorren su montón (`HeapWalk`) cada 20 s, durante 21 min. En uso / libre, en KB, a los 20 s y al final:
  - 2 relojes + 1 monitor: 2.364 / 623 → 2.344 / 1.799.
  - 20 relojes (unas 3 h de repintados de 2 relojes): 3.538 / 967 → 3.520 / 2.615, sin subir desde el minuto 10.
  - 1 reloj + 8 monitores: 3.290 / 1.031 → 3.289 / 2.896.
  - 2 relojes + 1 monitor capturando el fondo cada segundo (más de 1.000 capturas): 3.159 / 1.328 → 3.159 / 3.276.
- **Conclusión: repintar, leer el sistema y capturar el fondo no tienen fuga.** Lo que está en uso no crece, ni en KB ni en número de bloques; crecen los huecos libres del montón (fragmentación), que Windows amplía en bloques cada vez mayores (1, 2, 4, 8 MB). Por eso los bytes privados suben a escalones sin que suba el conjunto de trabajo. Sin probar así: música, red, notas y el buscador.
- Lección: los bytes privados no distinguen una fuga de la fragmentación. Se distingue recorriendo el montón y comparando los bloques en uso.

Reloj mundial de cuatro ciudades (`divider`, `align` en `grid`, `diff` en `time`) y Studio con una sola página de widgets, build release, 96 ppp, Windows 11, 23-12-2026. Tres copias a la vez, dos rondas con el orden invertido, con una copia de los widgets del usuario (7 y el buscador cerrado), conjunto de trabajo privado a los 60 s:
- 0.15.0: 8.112 y 8.284 KB; rama, con los mismos widgets: 8.368 y 8.360 KB (+0,2 MB, por debajo del umbral). Los mismos 46 módulos. CPU (segundos 5 a 60): 0.15.0 2,18 y 2,41 M ciclos/s; rama 2,88 y 2,48 M.
- La rama con el Reloj mundial nuevo en vez del anterior: 8.932 y 8.900 KB (**+0,55 MB**: la ventana pasa de 260 × 140 a 380 × 200, y su capa de fondo de 142 a 297 KB; el resto, sin separar). CPU: 2,10 y 2,04 M ciclos/s: cambia cada minuto y no cada segundo.
- Binario: 1.103.360 B (+3 KB). Studio: 684.544 B. Sin dependencias nuevas.

Inglés y español (`src/lang.rs`, el idioma en el registro; `translations` en los widgets), build release, 96 ppp, Windows 11, 23-12-2026. Dos copias a la vez, dos rondas con el orden invertido, con una copia de los widgets del usuario (7 y el buscador cerrado), conjunto de trabajo privado a los 60 s:
- Antes (`a54655a`): 8.500 y 8.716 KB; con los idiomas: 8.820 y 8.604 KB (+0,1 MB de media, por debajo del umbral). CPU (segundos 5 a 60): antes 3,19 y 3,30 M ciclos/s; después 3,37 y 3,36 M.
- Cambiar el idioma recarga los widgets, sin reiniciar. Probado con los ocho de serie en una copia aparte.
- Binario: 1.139.712 B (+36 KB: los textos en los dos idiomas). Studio: 700.416 B (+16 KB). Sin dependencias nuevas.

Crear widgets en Studio (`--render`, `--save`, `--export`, en procesos hijo; editor en `studio/ui/crear.js`), build release, 96 ppp, Windows 11, 23-12-2026. Dos copias a la vez, dos rondas con el orden invertido, con una copia de los widgets del usuario (8 y el buscador cerrado), Studio cerrado, conjunto de trabajo privado a los 60 s:
- Antes (el código de los idiomas): 8.492 y 8.492 KB; con el editor: 8.508 y 8.792 KB (+0,2 MB de media, por debajo del umbral). Los mismos 46 módulos. CPU (segundos 5 a 60): antes 5,64 y 5,23 M ciclos/s; después 5,70 y 5,34 M. **Sin cambio entre los dos**, aunque las dos copias pasan ese día de los ~5 M del umbral; no se ha buscado por qué (en la medición anterior, 3,2–3,4 M).
- Guardar desde el editor seis veces seguidas: ~1,2 s cada una, de los que 0,9 son la espera a que se deje de cambiar.
- Binario: 1.246.208 B (+106 KB: el dibujo a PNG, los valores de muestra y hacer el zip). Studio: 799.232 B (+99 KB). Sin dependencias nuevas.
- Lección: con `powershell -File`, `-Orden base,nueva` llega como un solo texto y no arranca las dos copias; con `-Command`, sí.

Fuentes (`font` en `text`), build release, 96 ppp, Windows 11, 23-12-2026. Trece copias a la vez, cada una con un reloj de 250 × 120 (hora y fecha) en una fuente, una sola tanda, conjunto de trabajo privado a los 60 s:
- La de siempre: 3.736 KB. Las doce probadas (siete se quedaron): de 3.480 a 3.876 KB. Los mismos 40 módulos. **Ninguna cuesta más.** Sin medir: varias fuentes en un mismo proceso.

Tamaño de letra, fuentes y colocación libre (`size` y `font` en `text`, componente `free`; las imágenes, en una pasada aparte debajo del texto), build release, 96 ppp, Windows 11, 23-12-2026. Dos copias a la vez, dos rondas con el orden invertido, con una copia de los widgets del usuario más uno con una imagen de 96 px y segundos, conjunto de trabajo privado a los 60 s:
- Antes (el código de los idiomas): 8.628 y 8.960 KB; ahora: 8.996 y 8.836 KB (+0,1 MB de media, por debajo del umbral). CPU (segundos 5 a 60): antes 2,78 y 3,21 M ciclos/s; ahora 3,30 y 2,70 M. **Sin coste.**
- Binario: 1.253.376 B. Studio: 812.032 B. Sin dependencias nuevas.
- Lección: un Harusaka de prueba con el buscador choca con el atajo del instalado, y mientras su aviso está abierto aplaza las recargas: parece que no carga lo que se guarda. Las pruebas van sin el buscador.

Código e IA en el editor (`studio/ui/codigo.js`; el permiso para dominios nuevos en `--save`), build release, 96 ppp, Windows 11, 23-12-2026. Dos copias a la vez, una sola ronda (el residente no cambia), con los mismos widgets que la medición anterior, conjunto de trabajo privado a los 60 s:
- Antes (el código de los idiomas): 8.740 KB; ahora: 8.952 KB (+0,2 MB, por debajo del umbral). CPU (segundos 5 a 60): 3,43 y 3,68 M ciclos/s.
- Binario: 1.255.936 B. Studio: 852.992 B. Sin dependencias nuevas.
- Lección: si un proceso hijo arranca el residente, este hereda su salida estándar y quien la lee (Studio) espera para siempre. `notify_resident` quita antes la herencia (`SetHandleInformation`).

Recortar imágenes (`crop`), recorrer con la rueda (`scroll` en `column`, y las notas) y el mejiro en Studio, build release, 96 ppp, Windows 11, 23-12-2026. Dos copias a la vez, dos rondas con el orden invertido, con una copia de los widgets del usuario más uno con una imagen (ninguno con `scroll`), Studio cerrado, conjunto de trabajo privado a los 60 s:
- 0.17.0: 8.860 y 8.632 KB; ahora: 9.160 y 8.692 KB (+0,2 MB de media, por debajo del umbral). Los mismos 46 módulos. CPU (segundos 5 a 60): 0.17.0 4,23 y 3,87 M ciclos/s; ahora 4,82 y 3,87 M. **Sin coste.** Sin medir: el consumo mientras se gira la rueda.
- Binario: 1.268.736 B (+13 KB). Studio: 870.912 B (+18 KB). Sin dependencias nuevas.
- Lección: con `SetTrimming`, DirectWrite descarta las líneas que no caben en el alto del layout y `GetLineMetrics` no las cuenta. Para saber cuánto ocupa un texto, el alto tiene que sobrar.

GIF (PNG animado en `image`; Studio convierte), build release, 96 ppp, Windows 11, 24-12-2026. Tres copias a la vez, dos rondas con el orden invertido, con una copia de los widgets del usuario (8, sin el buscador), conjunto de trabajo privado a los 60 s:
- 0.18.0: 7.212 y 6.808 KB; ahora, sin GIF: 7.364 y 7.000 KB (+0,2 MB, por debajo del umbral). Los mismos 47 módulos. CPU (segundos 5 a 60): 0.18.0 4,00 y 3,26 M ciclos/s; ahora 4,26 y 3,08 M. **Sin coste para quien no los usa.**
- Con un widget de 160 × 160 con un GIF de 128 px, 30 fotogramas y 10 por segundo, obligado a moverse siempre: 9.532 y 9.108 KB (**+2,1 MB**: 1,9 los fotogramas) y 17,32 y 13,70 M ciclos/s (**+11–13 M, unos 0,2–0,3 % de un núcleo**). Pasa del umbral del reposo, pero solo mientras se ve: tapado o con «Animaciones» apagado no se mueve ni arma su temporizador (probado con otra ventana encima).
- Binario: 1.280.512 B (+12 KB). Sin dependencias nuevas (característica `Win32_System_SystemServices` del crate `windows`).
- A 25 fotogramas por segundo y sin pasar por Direct2D (`View::advance`: se guarda una vez lo que hay debajo del GIF y cada fotograma se compone encima a mano), el mismo día, cinco copias a la vez, dos rondas con el orden invertido; el mismo GIF de 128 px (3 s), siempre en movimiento:
  - 0.18.0, sin GIF: 6.624 y 6.812 KB; 2,21 y 2,23 M ciclos/s.
  - Lo anterior, a 10 por segundo: 9.212 y 9.060 KB; 10,53 y 10,06 M (**+8,1 M**).
  - Ahora, a 10: 8.908 y 8.852 KB; 4,38 y 3,97 M (**+2,0 M**). A 20: 11.120 y 11.200 KB; 5,85 y 6,42 M (+3,9 M). A 25: 12.252 y 11.876 KB; 7,65 y 6,44 M (**+4,8 M, un 0,1 % de un núcleo**; 24,8 cambios por segundo contados en la ventana).
  - La memoria son los fotogramas (ancho × alto × 4 cada uno): 75 de 128 px, 4,7 MB. Tope: 8 MB por imagen y 12 entre todas.
  - Binario: 1.284.608 B. Studio: 886.784 B. Sin dependencias nuevas.
- Lección: Windows no avisa por el gancho de ventana activa si se cierra una ventana que no era la activa: el GIF que tapaba sigue quieto hasta el siguiente cambio de ventana.

Degradado en el fondo de los widgets (`degradado` por copia en `escritorio.json`; pinceles lineal y radial de Direct2D), build release, 96 ppp, Windows 11, 24-12-2026. Cinco copias a la vez, dos rondas con el orden invertido, con una copia de los widgets del usuario (8, sin el buscador ni GIF), todos con el mismo fondo, conjunto de trabajo privado a los 60 s:
- Con cristal: 0.18.0, 6.716 y 7.548 KB; ahora, 7.244 y 7.108 KB. **Sin coste para quien no lo usa.** CPU (segundos 5 a 60): 0.18.0 4,01 y 3,04 M ciclos/s; ahora 3,22 y 3,15 M.
- Los 8 en color liso: 7.404 y 7.160 KB; 2,76 y 3,11 M ciclos/s. En degradado recto: 8.072 y 8.152 KB; 3,35 y 3,68 M. En círculo: 8.212 y 8.064 KB; 3,25 y 3,80 M. Frente al liso, **+0,8 MB entre los 8 (unos 100 KB por widget) y +0,6 M ciclos/s**, por debajo de los umbrales.
- Binario: 1.291.264 B. Studio: 898.048 B. Sin dependencias ni características nuevas.

Escritorios (`src/desks.rs`: varios guardados; `src/share.rs`: compartir en un `.hdesk`, en procesos hijo), build release, 96 ppp, Windows 11, 24-12-2026. Dos copias a la vez, dos rondas con el orden invertido, con los mismos widgets, un solo escritorio y Studio cerrado, conjunto de trabajo privado a los 60 s:
- 0.19.0: 6.900 y 7.136 KB; ahora: 7.000 y 7.096 KB. **Sin coste.** CPU (segundos 5 a 60): 0.19.0 2,41 y 2,83 M ciclos/s; ahora 3,16 y 2,42 M. Módulos: 46 o 50 en las dos versiones, según la ronda.
- Binario: 1.394.688 B (+103 KB). Studio: 933.888 B (+32 KB). Sin dependencias nuevas (característica `Win32_System_Com_StructuredStorage` del crate `windows`, para escribir JPEG con WIC).
- Lección: el atajo de las notas (`Alt+N`) también choca con el del instalado: en una prueba aislada, su aviso abierto frena las recargas, como con el buscador.

Una regresión se mide en valores absolutos: conjunto de trabajo privado +1 MB o más, o CPU en reposo por encima de 0.1% de un núcleo. Las diferencias relativas pequeñas sobre cifras tan bajas son ruido y no justifican más mediciones.
