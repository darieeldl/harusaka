# Próximos pasos

## Hecho
- Prototipo 0: reloj en una ventana con capas, Direct2D por software.
- Prototipo 1: el reloj descrito en `widget.json`, planificador central y repintado por región.
- Prototipo 2: bandeja del sistema, recarga e instancia única.
- Prototipo 3: varios widgets, proveedor `system`, componentes `bar` y `ring`.
- Prototipo 4: panel glass con el fondo de escritorio desenfocado; se actualiza al cambiar el fondo desde Configuración.
- Prototipo 5: buscador de apps y web con Alt+Shift+Espacio (widget de acción: `action`, `input`, `list`, proveedor `apps`). Leer y abrir apps lo hacen procesos hijo de corta vida, excepción a «un solo proceso residente»: el Shell y la Store cargan bibliotecas que Windows no descarga. Los hijos no activan la detección de instancia única y solo abren un identificador que esté en la lista de apps (o una URL `https://`), no texto libre (ver `CLAUDE.md`).
- Aviso al abrir una segunda copia (dice dónde está la que ya está en marcha). Si el atajo de un widget de acción está ocupado, el aviso dice que el widget se cargó sin atajo, no que no se pudo cargar.
- Medidas del buscador (18-12-2026): con el buscador cerrado no hay coste en memoria ni en CPU (comparado con el binario anterior en la misma tanda); 20 usos seguidos sin ventanas olvidadas ni subida del conjunto de trabajo; el atajo ocupado se avisa y lo demás sigue. Prueba de memoria de 1 h hecha (queda una pregunta abierta: ver «Siguiente», punto 1).
- Prototipo 6: instalar paquetes `.hwidget` (zip) abriéndolos con Harusaka o con «Instalar widget…» en la bandeja. Lo hace un proceso hijo (`--install`) con lista blanca de rutas, límites contados al descomprimir y confirmación; sustituye por `id` la versión instalada y avisa al residente para que recargue. El residente no cambia de memoria; el binario sube 141 KB.
- Mejoras del buscador: mover el cursor (←/→, Ctrl por palabras, Inicio, Fin, Supr, clic en el texto), Ctrl+V, alto de la ventana ajustado a los resultados, apps recientes (con la búsqueda vacía y en los empates; solo en el equipo) e iconos de las apps (caché en disco que crea el proceso hijo; el residente compone a mano solo los visibles). Sin coste de memoria medible.
- Glass con fondos animados (Wallpaper Engine, Lively…): se detecta la ventana del fondo animado y se captura la pantalla reducida, sin las ventanas propias (`WDA_EXCLUDEFROMCAPTURE`) y solo si nada tapa los widgets; al mostrarse el escritorio (con dos capturas de seguimiento) y cada minuto mientras se ve. Sin coste de memoria ni de CPU medible.
- Varias copias del mismo widget (pasos 1 a 3): `escritorio.json` en la carpeta de widgets con las copias y su posición; arrastrar para mover; clic derecho para añadir o quitar una copia, y «Quitar widget…» (con confirmación) en la última. Cada copia cuesta lo que un widget más.
- Detalles de las copias (probados a mano, sin coste de memoria ni de CPU):
  - Al arrastrar, el widget se pega a los bordes del área de trabajo (en el borde o a 24 px, como la pila) y a los widgets de al lado (alineado o a 16 px); con Alt, no. Decisión: bordes y widgets en vez de una rejilla, porque alinear con lo que ya hay es lo que deja el escritorio ordenado, y una rejilla fija no encaja con widgets de tamaños distintos.
  - «Bloquear posición», global (en el menú del widget y en el de la bandeja), guardado en `escritorio.json` y se mantiene al reiniciar. Decisión, confirmada con el usuario: uno para todos, porque lo que se quiere evitar es mover el escritorio sin querer.
  - «Quitar widget» en la bandeja: submenú con todos los widgets, también los de acción (el buscador), que no tienen ventana y antes no se podían quitar.
  - El menú del widget muestra siempre «Quitar esta copia» (en gris si es la única) y «Quitar widget…» (quita todas sus copias y lo dice al confirmar). Antes «Quitar widget…» solo salía con la última copia y confundía.
- Detalles del buscador (probados a mano, sin coste con el buscador cerrado):
  - Seleccionar texto: Shift con flechas, Inicio y Fin (Ctrl, por palabras), Ctrl+A, arrastrar o Shift+clic; Ctrl+C copia y Ctrl+X corta. Escribir, pegar o borrar sustituye lo seleccionado.
  - Quitar una app de recientes: Supr con el campo vacío; la fila elegida lo indica («Supr: quitar»). Decisión: Supr y no un menú, porque el buscador se usa con el teclado y con el campo vacío Supr no hacía nada.
  - Iconos en la primera apertura: el proceso hijo, al terminar de escribir la caché, avisa a la ventana anfitriona (`ICONS_MSG`, como el aviso del instalador) y, si el buscador sigue abierto, la vuelve a abrir y se repinta. Sin sondeo.
- Glass animado con la última captura guardada (probado a mano): el mapa de la última captura se guarda en `%LOCALAPPDATA%\Harusaka\captura-glass.bin` (la primera de la sesión y luego como mucho cada 10 min) y al arrancar se usa, si es del mismo monitor y escala, hasta la primera captura nueva. Antes el panel salía liso hasta ver el escritorio. Cuesta lo que el glass ya costaba con una captura (ver `CLAUDE.md`).
- Proveedor de red `http-json` (probado a mano, sin coste para quien no lo usa): clima y otros datos de internet, con permisos por dominio (`permissions.network`) que se enseñan al instalar. La petición la hace un proceso hijo (`--fetch`) con WinHTTP; el residente solo lee una caché pequeña en disco. Ejemplo: `examples/weather` (Open-Meteo, sin clave).
- Ajustes por copia (PR #15, probados a mano, sin coste en el residente): `settings` en el formato (`place` y `choice`, ver `docs/hwidget-v1.md` §4.2), guardados por copia en `escritorio.json`, usables en textos y en la `url` de `http-json` (solo después del dominio). En el menú del widget: los `choice` como submenú (°C / °F) y los `place` con «Ciudad: Madrid…», que abre una ventana para buscar la ciudad por su nombre (proceso hijo `--pick-place`, buscador de Open-Meteo). El clima de ejemplo usa ciudad y unidades.
- Harusaka Studio (PR #16): programa aparte con WebView2 (decidido con el usuario el 19-12-2026; maqueta «D · La mezcla», https://claude.ai/artifact/Dnio123ydLEMgG2YTYn4Pu). Galería, Mis widgets (escritorio en miniatura, arrastrar, ajustes de cada copia) y Ajustes. Se abre desde la bandeja, no gasta nada cerrado.
  - Atajos y modo juego (20-12-2026, a raíz de que el buscador se abría solo al jugar: Shift = correr, Espacio = saltar). El atajo por defecto pasa a **Alt+Espacio** (decidido con el usuario). El usuario elige otro en Studio > Ajustes (`atajos` en `escritorio.json`). **Modo juego** (decisión técnica): mientras la ventana activa ocupa su monitor entero, Harusaka suelta los atajos con `UnregisterHotKey`, para que las teclas lleguen al juego. Se mira al cambiar de ventana (`EVENT_SYSTEM_FOREGROUND`), 2 veces más en los 4 s siguientes y al pulsar el atajo; mientras dura, cada 5 s para salir de él (nunca en reposo en el escritorio).
  - Medido el 20-12-2026 (tanda alterna, 1 reloj + 1 monitor + buscador cerrado, conjunto de trabajo privado a los 60 s): antes de Studio (`b9afccc`) 4.744 y 4.792 KB, 1,58 y 1,87 M ciclos/s; con Studio y el modo juego (`2d79b20`) 5.088 y 5.048 KB, 1,91 y 2,09 M ciclos/s. Los mismos 40 módulos. +0,3 MB y CPU dentro de la oscilación habitual: por debajo del umbral de regresión.
- Pulido (PR #17, 20-12-2026):
  - **Zona horaria por copia** (hecho, probado): ajuste `zone` y `"zone"` en las fuentes `time` (ver `docs/hwidget-v1.md` §4 y §4.2); ejemplo `examples/world-clock` (falta su `preview.png` real: hoy es la del reloj). Decisiones técnicas:
    - La zona se guarda con la clave de Windows (`SA Pacific Standard Time`) y el nombre de la ciudad elegida («Lima»). La hora la calcula Windows (`SystemTimeToTzSpecificLocalTimeEx`, con el horario de verano de cada año): sin base de datos de zonas propia.
    - La lista de zonas con sus nombres en el idioma del usuario la lee Studio del registro, no el residente (cargaría `tzres.dll`). El residente solo comprueba que la clave existe.
    - Se elige en Studio (buscando por ciudad, sin tildes, o por desfase). El menú del widget («Zona horaria: Lima…») abre Studio con esa copia elegida (`--focus`, o `COPY_FOCUS` si ya está abierto) en vez de otra ventana propia como «Ciudad…».
  - **Cachés de red sin uso** (hecho, probado): al cargar los widgets se borran las de `%LOCALAPPDATA%\Harusaka\red` que no usa ninguna fuente, si tienen más de 2 min (un hijo puede estar escribiendo).
  - **Escalado** (hecho, probado el 20-12-2026 a 100 → 125 → 150 → 100 % con Harusaka en marcha): la escala se lee del monitor principal (`GetDpiForMonitor`) y no de `GetDpiForSystem`, que se queda con la del inicio de sesión. Al cambiarla (`WM_DPICHANGED`, `WM_DISPLAYCHANGE`), Harusaka rehace el dibujo, los widgets y el icono de la bandeja sin reiniciarse. La ventana de «Ciudad…» usa la escala de su monitor. Las posiciones de `escritorio.json` se guardan con la escala en que se colocaron (`escala`) y cada carga las convierte desde ella: sin eso, los widgets, al crecer, se solapaban. Cada widget se ancla al borde más cercano de su monitor (el monitor entero, no la zona de trabajo: el usuario tiene la barra arriba y widgets debajo de ella), para que los de la derecha no se salgan de la pantalla, y nunca se convierte desde una posición ya convertida, para que volver a la escala de antes los deje en su píxel exacto. Un cambio de escala con un menú o un aviso de Harusaka abierto se aplica al cerrarlo (antes se perdía; lo mismo con la recarga tras instalar y las órdenes de Studio). Comprobado: widgets, buscador (840 px de ancho = 560 × 1,5) y «Ciudad…» nítidos y a su tamaño; al volver al 100 %, todo en su sitio. Probado también un escritorio con widgets en las cuatro esquinas: ninguno se sale ni se solapa.
  - **Studio más ligero en disco** (hecho, medido el 20-12-2026): WebView2 sin actualizar componentes ni caché de sombreadores, caché de disco de 1 MB, y al abrir se borran restos que Studio no usa (filtros de anuncios, voz, separación silábica…). Tanda alterna (Studio abierto 12 s, el binario anterior y el nuevo): memoria igual, 86,2 y 86,8 MB antes, 85,3 y 82,6 MB ahora (conjunto de trabajo privado de los 7 procesos). En disco, el perfil se queda en 6,6 MB; con el anterior crecía (8,5 → 9,8 MB en dos aperturas, y 37 MB tras unos días, sobre todo por componentes que WebView2 descarga solo).
  - Medido el 20-12-2026 (tanda alterna main `2d79b20` / rama, 1 reloj + 1 monitor + buscador cerrado, conjunto de trabajo privado a los 60 s): main 4.860 y 4.904 KB, 2,00 y 1,85 M ciclos/s; rama 4.820 y 4.788 KB, 1,83 y 2,01 M ciclos/s. Los mismos 40 módulos: **sin coste**. Binarios: `harusaka.exe` 798.208 B (+14 KB), `harusaka-studio.exe` 522.240 B (+34 KB). Sin dependencias nuevas (característica `Win32_System_Time` en el motor y `Win32_System_Registry` en Studio).
  - **Apilado** (hecho, probado): las copias que nunca se movieron se apilaban a la derecha sin mirar las demás y, a 150 %, el Reloj mundial pisaba el monitor de sistema. Ahora el apilado esquiva las colocadas a mano: baja por debajo de ellas o pasa a la columna siguiente (y si no queda sitio en toda la pantalla, arriba a la derecha, como antes).
- **Primera versión pública, 0.1.0** (PR #19 y #20, publicada el 20-12-2026): README en español con captura (4 widgets de ejemplo sobre fondo liso, sacada con una carpeta de prueba, sin el fondo ni los widgets del usuario), versión `v0.1.0` en GitHub con el instalador, compilación en GitHub Actions (`.github/workflows/compilar.yml`: fmt, clippy, pruebas e instalador en cada PR, en main y en las etiquetas `v*`) y política de firma (`docs/FIRMA.md`). La solicitud a SignPath Foundation, cuando el usuario decida (ver «Fuera del código»).
- **Instalable** (PR #18, 20-12-2026): que Harusaka se pueda usar a diario y compartir.
  - **Iniciar con Windows** (hecho, probado): interruptor en Studio > Ajustes. Lo escribe el residente en `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (sin administrador; Windows lo enseña en Configuración > Aplicaciones > Inicio), apuntando a este `harusaka.exe`. Una entrada que apunta a otra copia cuenta como apagado.
  - **Instalador** (hecho, probado): `installer/build.ps1` compila y crea `dist\Harusaka-<versión>-instalador.exe` (2,8 MB) con Inno Setup 6 (`installer/harusaka.iss`). Decisiones técnicas:
    - **Inno Setup** y no un instalador propio: herramienta probada para lo delicado (actualizar encima, desinstalar, asociaciones, entrada en Aplicaciones). Solo se usa al compilar: no entra en Harusaka.
    - **Para el usuario, sin administrador**: `%LOCALAPPDATA%\Programs\Harusaka`, registro en `HKCU`. Una sola pantalla (iniciar con Windows, marcada) y el idioma de Windows. Estilo oscuro/claro según Windows.
    - Antes de copiar o desinstalar cierra Harusaka y Studio con `WM_CLOSE` (como «Salir»); Harusaka además atiende `WM_ENDSESSION`, que envía el gestor de reinicio de Windows.
    - Al desinstalar: borra las cachés (`%LOCALAPPDATA%\Harusaka`), quita la entrada de inicio (también si se activó desde Studio) y la asociación de `.hwidget` solo si sigue siendo la suya; pregunta si borrar también los widgets (por defecto, no).
    - **Icono**: `assets/harusaka.ico`, el mismo dibujo que el de la bandeja, generado con `cargo test --release write_icon -- --ignored` (también las imágenes del instalador). Va dentro de los dos ejecutables (`embed-resource`, dependencia solo de compilación; +43 KB cada uno). Provisional: el usuario decide el icono definitivo.
    - Probado (20-12-2026): instalar (1 s), actualizar encima con Harusaka abierto (lo cierra), desinstalar (conserva los widgets), la asociación de `.hwidget` (se respeta otra elegida después) y sin la tarea de inicio. Instalado ocupa 6,3 MB, casi todo el desinstalador de Inno Setup (Harusaka 849 KB, Studio 566 KB).
  - Medido el 20-12-2026 (tanda alterna main `2d435ac` / rama, 1 reloj + 1 monitor + buscador cerrado, conjunto de trabajo privado a los 60 s): main 4.384 y 4.432 KB, 1,57 y 1,55 M ciclos/s; rama 4.268 y 4.368 KB, 1,50 y 1,44 M ciclos/s. Los mismos 40 módulos: **sin coste**.
- **Avisar de versiones nuevas** (PR #21, 20-12-2026; publicado en la versión 0.2.0; código en `src/update.rs`). Decisiones técnicas:
  - **Proceso hijo** `--check-update`, como `--fetch`: pide `https://api.github.com/repos/darieeldl/harusaka/releases/latest` con WinHTTP (las mismas comprobaciones que `net::get`), guarda `tag_name` en `%LOCALAPPDATA%\Harusaka\ultima-version.txt` y avisa al residente. El residente solo arma un temporizador.
  - **Cuándo**: unos 3 min después de arrancar, si la última comprobación tiene más de un día (fuera del arranque de Windows y de las mediciones a los 60 s), y después cada 24 h. No envía nada del usuario. Las versiones con sufijo (`-beta`) no cuentan.
  - **Aviso**:
    - si hay una versión más nueva, el menú de la bandeja ofrece «Descargar Harusaka x.y.z…»;
    - la primera vez que se ve cada versión, sale un aviso de Windows (globo de la bandeja), sin sonido y respetando «No molestar»; con un clic abre la página de la versión;
    - no se descarga ni se instala nada solo: eso necesitaría la firma para ser seguro, y lo decide el usuario.
  - **Studio > Ajustes**:
    - la versión, el estado («Tienes la última versión (comprobado hoy a las…)», «Hay una versión nueva», «No se pudo comprobar»);
    - un botón «Buscar ahora», que pasa a «Descargar x.y.z» cuando la hay. El botón lo pidió el usuario a criterio de Claude; se añadió porque cuesta poco y deja comprobarlo sin esperar al día siguiente;
    - un interruptor «Avisar de versiones nuevas» (`"versiones": false` en `escritorio.json`), porque es una conexión que el usuario no pidió.
  - Probado el 20-12-2026:
    - el hijo contra GitHub: 1,2 s, guarda 0.1.0;
    - la pantalla de Ajustes en sus cuatro estados;
    - con una copia compilada como 0.0.9: «Buscar ahora» encuentra la 0.1.0 y Windows registra el aviso; una segunda búsqueda no repite el aviso; apagar y encender escribe y quita `"versiones": false`; no queda ningún hijo.
  - Lección: con `NIIF_USER | NIIF_LARGE_ICON` y el icono pequeño de la bandeja en `hBalloonIcon`, Windows acepta la llamada pero no muestra ni registra el aviso. Sin icono propio (`NIIF_NONE`) funciona, y Windows 11 ya pone el icono y el nombre de la aplicación.
  - Medido el 20-12-2026 (tanda alterna main `4a4581f` / rama, 1 reloj + 1 monitor + buscador cerrado, conjunto de trabajo privado a los 60 s; la primera comprobación es a los 3 min, fuera de la medida): main 4.768 y 4.736 KB, 1,93 y 1,81 M ciclos/s; rama 4.788 y 4.972 KB, 1,97 y 1,83 M ciclos/s. Los mismos 40 módulos: **sin coste**. Binario: 858.624 B (+9 KB). Sin dependencias nuevas.
- **Versión 0.2.0** (publicada el 20-12-2026): trae el aviso de versiones nuevas. Quien tenga la 0.1.0 tiene que actualizar una vez a mano: esa versión no sabe buscar.
- **Formato `.hwidget` versión 1** (PR #23, publicado con Harusaka 0.3.0 el 20-12-2026). Documento: `docs/hwidget-v1.md` (antes `hwidget-v0.md`). Decisiones técnicas, tomadas revisando el borrador entero:
  - **Promesa de compatibilidad** (§8): Harusaka leerá siempre el formato 1. Dentro del 1 solo se añade (claves opcionales, componentes, proveedores, campos, tipos de ajuste, límites más amplios); nunca se quita, cambia ni estrecha nada. Lo que rompa algo, solo con `"format": 2`.
  - **El 0 se sigue leyendo** con las reglas del 1. Era un borrador sin widgets de terceros conocidos, así que las reglas nuevas se aplican también a él. Los widgets ya instalados del usuario (formato 0) cumplen todas.
  - **Se cerraron huecos antes de fijarlo**, porque después ya no se puede:
    - `version`: tres números sin sufijos (`1.0.0`), para que la galería pueda compararlas al actualizar;
    - `name`: de 1 a 64 caracteres, sin saltos de línea;
    - nombres de fuentes de `data` y de campos de `http-json`: letras ASCII, cifras y `_`, hasta 32 (como los de `settings`). Antes un punto en el nombre rompía las plantillas;
    - `style` de `text`, opcional (`body`): relajar es compatible, y facilita el primer widget.
  - **Datos para la galería** (opcionales): `description`, `author`, `license` (SPDX) y `homepage` (`https://`). Studio los enseña en la tarjeta de la Galería (el crédito del autor, siempre visible), y el diálogo de instalación enseña el autor y la descripción.
  - **Fuera del formato 1** (§9, «Previsto»), porque el motor no los tiene y fijarlos sin probarlos sería prometer a ciegas: `image`, `spacer`, `grid`, `sparkline`, `heatmap`, las superficies `solid` y `none`, batería y red en `system`, ajustes en widgets de acción y textos traducidos. Llegarán como añadidos.
  - **Avisos**: un componente, estilo, proveedor, tipo de ajuste o superficie desconocidos, o un `format` mayor que 1, dicen «si el widget es para una versión más nueva de Harusaka, actualiza Harusaka».
  - Los ejemplos pasan a `"format": 1`, con descripción, autor y licencia, y suben de versión (1.0.1, 1.1.1).
  - Probado: 94 pruebas, entre ellas una nueva con las reglas del formato 1; la Galería de Studio con y sin los datos nuevos; el diálogo de instalación con el paquete del clima (respondiendo «No»: no queda nada a medias).
  - No medido: solo cambia la carga del `widget.json` y guarda cuatro textos cortos más por widget, nada en el bucle de ejecución.

- **Facilitar la creación de widgets** (PR #24 y #25, 20-12-2026), publicado con Harusaka 0.4.0. (Se llamó 0.4.0 y no se volvió a subir la 0.3.0, que ya estaba publicada sin esto: quien la tuviera no recibiría el aviso.) Decisiones técnicas:
  - **Recarga al guardar.** El residente vigila la carpeta de widgets con `FindFirstChangeNotification` (un aviso de Windows que se espera en el mismo `MsgWaitForMultipleObjectsEx` que el del fondo: sin hilos ni sondeo). Tras un aviso espera 300 ms sin más avisos (un editor guarda en varios pasos) y compara la huella de los `widget.json` (ruta, fecha y tamaño; solo metadatos, sin abrir nada). Solo si cambió, recarga. Guardar `escritorio.json` al mover un widget despierta al proceso, pero no recarga.
  - **Se recargan todos, no solo el que cambió.** Recargar es lo mismo que «Recargar widgets» de la bandeja: conserva posiciones y ajustes, y los datos de red salen de la caché (no se repiten peticiones). Separar la carga por widget obligaba a partir `App::load` en dos caminos; con 32 widgets como máximo y una recarga que solo hace quien está creando uno, no compensa. Se puede hacer más adelante sin cambiar nada visible.
  - Con un menú o un aviso abierto, se espera a que se cierre. Si el archivo tiene un error, el widget sigue con la versión anterior y se avisa, como al recargar a mano.
  - **Errores con línea y columna** (`src/jsonpos.rs`). Los de sintaxis traen la posición de `serde_json` y se explican en castellano (con pistas para comentarios y comillas simples, los fallos típicos de quien viene de JavaScript). Los de contenido empiezan por la ruta de lo que falla (`ui.children[1]:`, `data.now.every:`, `"version"`): esa ruta se busca en el texto con un recorrido mínimo, solo sobre JSON que `serde_json` ya aceptó y sin indexar a ciegas. Si no cuadra, el error sale sin posición: nunca se adivina. Así no hubo que tocar los ~40 sitios que dan errores.
  - Un campo mal escrito (`{{now.minutos}}`) dice qué campos tiene la fuente.
  - **Guía «Tu primer widget»** (`docs/primer-widget.md`): un reloj, cómo cambiarlo, los errores típicos, las reglas que conviene saber y cómo empaquetarlo. Una prueba carga sus ejemplos tal como están escritos, para que no se desfase.
  - Probado: 101 pruebas; entre ellas, el aviso de Windows sobre una carpeta temporal y la huella (no cambia con `escritorio.json`, `preview.png` ni carpetas vacías). En vivo, con 1 reloj + 1 monitor + buscador: guardar el reloj con otro ancho lo cambia en menos de 2 s; reescribir `escritorio.json` no recarga (las mismas ventanas); un archivo roto avisa con «línea 8, columna 3» y los widgets siguen como estaban; arreglarlo lo vuelve a cargar solo.
  - Medido el 20-12-2026 (tanda alterna main `f5b6b6c` / main con el paso 3, 1 reloj + 1 monitor + buscador cerrado, conjunto de trabajo privado a los 60 s): antes 4.560 y 4.764 KB, 1,54 y 2,60 M ciclos/s; ahora 4.788 y 4.900 KB, 2,24 y 2,70 M ciclos/s. Los mismos 40 módulos: **sin coste** (la CPU, dentro de la oscilación habitual de 1,5–2,9 M). Binario: 883.200 B (+20 KB). Sin dependencias nuevas.
  - Lección: la integración continua saca los archivos con CRLF; una prueba que lea un `.md` con `include_str!` tiene que normalizar los saltos de línea.
  - Idea para después: un JSON Schema del formato, para que VS Code complete y marque errores mientras se escribe (`"$schema"` es una clave desconocida, que se ignora).

## En curso
- Pendiente en Studio: botón «Usar mi ubicación» (servicio de ubicación de Windows, con su permiso; nunca adivinarla por la IP); peso aproximado de cada widget en la Galería; el fondo real del escritorio en la miniatura (hoy un degradado).

## Siguiente, en orden
Propuesto el 20-12-2026, con la versión 0.1.0 ya pública. Los cinco primeros, en este orden:
1. **Avisar de versiones nuevas** (hecho, versión 0.2.0): Harusaka mira en GitHub una vez al día si hay una versión nueva y lo avisa. Lo hace un proceso hijo de corta vida, como el del clima, así que no queda nada residente.
2. **Cerrar la versión 1 del formato `.hwidget`** (hecho, versión 0.3.0) (`"format": 1`): fijarlo antes de que otros creen widgets, para que una versión nueva de Harusaka no los rompa. Revisar el borrador entero (nombres, tipos, límites) y decidir qué queda fuera de la v1.
3. **Facilitar la creación de widgets** (hecho, 20-12-2026):
   - recargar solo el widget cuyo `widget.json` cambia al guardarlo (vigilando la carpeta con un aviso del sistema, sin sondear);
   - errores con la línea y la columna;
   - una guía corta, «Tu primer widget».
4. **«Explorar»: widgets de la comunidad** (antes «Galería para compartir»; decidido con el usuario el 20-12-2026). La idea del usuario: algo como un *workshop* de juegos, pero para widgets y a nuestro modo.
   - **Cuentas** (decisión del usuario): Harusaka no tiene cuentas propias, ni para usarlo ni para guardar la configuración. Para subir un widget, la cuenta de GitHub del autor, que se usa en la web de GitHub: **nunca se conecta una cuenta a Harusaka** (no se guarda ningún token en el equipo). Explorar, instalar y actualizar son descargas anónimas. La configuración se llevará a otro equipo con exportar e importar un archivo, más adelante.
   - **Nombres** (decisión del usuario): la sección de la comunidad en Studio se llama «Explorar». La «Galería» de ahora (los widgets instalados) pasa a llamarse «Instalados».
   - **Cómo** (decisiones técnicas): un repositorio de GitHub con el catálogo. Cada widget llega como propuesta de cambio; una comprobación automática lo valida con el mismo lector del formato que usa Harusaka y una persona lo revisa antes de publicarlo. La comprobación genera un índice que Studio descarga. Coste: 0 €; en el residente, nada (todo en Studio y en procesos hijo).
   - **Fases, en orden:**
     1. El repositorio del catálogo, con la validación y el índice.
     2. En Studio, «Explorar»: ver e instalar con un clic, con el instalador de siempre y su confirmación de permisos.
     3. Avisos de actualización de los widgets instalados (comparando `version`).
     4. Comentarios y valoraciones con GitHub Discussions: Studio abre la página del widget en el navegador.
   - Categorías y búsqueda: una clave opcional nueva, `tags`, añadida al formato 1 (§8). Descargas: el contador de GitHub de cada archivo, que no es telemetría nuestra.
   - No se hará: votar sin salir de la app ni contar cuántos tienen puesto cada widget (sería telemetría).
5. **Varios monitores**: glass y escalado fuera del monitor principal. Necesita un equipo con dos monitores (ver «Medidas que necesitan otro equipo»).

Además:
- **Prueba de memoria de unas 3 h** (se lanza cuando el usuario deje la PC): 2 relojes + 1 monitor + buscador cerrado, una muestra cada 15 min. 8 h es más de lo necesario: basta ver si los bytes privados siguen quietos tras los escalones o siguen subiendo. Resuelve la pregunta abierta de la prueba de 1 h (18-12-2026, ver `CLAUDE.md`, P5): los bytes privados subieron +812 KB a escalones y se quedaron quietos los últimos 15 min, sin que creciera el conjunto de trabajo privado. Si se estabilizan, es el montón; si siguen subiendo, es una fuga, y entonces se busca la causa con UMDH (herramientas de depuración de Windows: dos instantáneas del montón separadas 1 h dicen qué pila reservó lo que sobra).
- **Más widgets** (paso grande A), propuesto en este orden (20-12-2026). **En pausa hasta que el usuario decida el aspecto**:
   1. **Notas rápidas**: widget de acción como el buscador (atajo, campo de texto, guardado en disco). Decisiones del usuario pendientes: el atajo (propuesto Alt+N), una nota o varias, y si además puede quedarse en el escritorio como un pósit.
   2. **Calendario**: el mes en cuadrícula con el día de hoy; necesita un componente `grid` y usa el proveedor `time`. Los eventos (Outlook, Google) necesitan cuentas e internet: más adelante.
   3. **Música que suena**: canción, artista y botones. Windows lo da con WinRT (`GlobalSystemMediaTransportControlsSessionManager`), que puede pesar en el residente: medirlo antes de comprometerse.

## Medidas que necesitan otro equipo o cambiar la pantalla
- Monitor en el que aparece el buscador (el del ratón), con dos monitores.
- Glass (fondo estático y animado) en monitores secundarios: hoy solo el principal; un widget en otro monitor usa el panel liso. Se hace cuando haya un equipo con dos monitores para probarlo (el usuario no tiene segundo monitor).
- Escalado con dos monitores de escalas distintas (hoy se usa la del principal para todos).

## Fuera del código
- Firma de código, por Smart App Control (bloquea los programas sin firma, sin excepciones por programa). Opciones vistas el 20-12-2026: SignPath Foundation (gratis para código abierto, hay que solicitarlo y pueden rechazar proyectos pequeños; firma como «SignPath Foundation»), Certum para código abierto (unos 69 € el primer año y 29 €/año, precio sin confirmar), Azure Artifact Signing (unos 10 $/mes; para particulares, solo EE. UU. y Canadá). Propuesto: solicitar SignPath al publicar la primera versión en GitHub. Lo decide el usuario (gasto).
- Comprobar la marca «Harusaka» en INDECOPI. Lo decide el usuario.
- Idioma: Harusaka y Studio solo están en español. Traducirlos al inglés ampliaría quién puede usarlo y crear widgets. Es una decisión de producto del usuario.

## Fase 3 (más adelante)
- Galería estilo Workshop:
  - Instalar con un clic.
  - Actualizaciones automáticas.
  - Vista previa y etiquetas.
  - Autor y licencia en el manifiesto.
  - Permisos visibles antes de instalar (el diálogo de instalación ya enumera los dominios de red; en la galería, también antes de descargar).
  - Índice inicial en un repositorio de GitHub, sin servidor propio.
  - El crédito del creador, siempre visible.
