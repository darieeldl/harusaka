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
- Ajustes por copia (PR #15, probados a mano, sin coste en el residente): `settings` en el formato (`place` y `choice`, ver `docs/hwidget-v0.md` §4.2), guardados por copia en `escritorio.json`, usables en textos y en la `url` de `http-json` (solo después del dominio). En el menú del widget: los `choice` como submenú (°C / °F) y los `place` con «Ciudad: Madrid…», que abre una ventana para buscar la ciudad por su nombre (proceso hijo `--pick-place`, buscador de Open-Meteo). El clima de ejemplo usa ciudad y unidades.
- Harusaka Studio (PR #16): programa aparte con WebView2 (decidido con el usuario el 19-12-2026; maqueta «D · La mezcla», https://claude.ai/artifact/Dnio123ydLEMgG2YTYn4Pu). Galería, Mis widgets (escritorio en miniatura, arrastrar, ajustes de cada copia) y Ajustes. Se abre desde la bandeja, no gasta nada cerrado.
  - Atajos y modo juego (20-12-2026, a raíz de que el buscador se abría solo al jugar: Shift = correr, Espacio = saltar). El atajo por defecto pasa a **Alt+Espacio** (decidido con el usuario). El usuario elige otro en Studio > Ajustes (`atajos` en `escritorio.json`). **Modo juego** (decisión técnica): mientras la ventana activa ocupa su monitor entero, Harusaka suelta los atajos con `UnregisterHotKey`, para que las teclas lleguen al juego. Se mira al cambiar de ventana (`EVENT_SYSTEM_FOREGROUND`), 2 veces más en los 4 s siguientes y al pulsar el atajo; mientras dura, cada 5 s para salir de él (nunca en reposo en el escritorio).
  - Medido el 20-12-2026 (tanda alterna, 1 reloj + 1 monitor + buscador cerrado, conjunto de trabajo privado a los 60 s): antes de Studio (`b9afccc`) 4.744 y 4.792 KB, 1,58 y 1,87 M ciclos/s; con Studio y el modo juego (`2d79b20`) 5.088 y 5.048 KB, 1,91 y 2,09 M ciclos/s. Los mismos 40 módulos. +0,3 MB y CPU dentro de la oscilación habitual: por debajo del umbral de regresión.
- Pulido (PR #17, 20-12-2026):
  - **Zona horaria por copia** (hecho, probado): ajuste `zone` y `"zone"` en las fuentes `time` (ver `docs/hwidget-v0.md` §4 y §4.2); ejemplo `examples/world-clock` (falta su `preview.png` real: hoy es la del reloj). Decisiones técnicas:
    - La zona se guarda con la clave de Windows (`SA Pacific Standard Time`) y el nombre de la ciudad elegida («Lima»). La hora la calcula Windows (`SystemTimeToTzSpecificLocalTimeEx`, con el horario de verano de cada año): sin base de datos de zonas propia.
    - La lista de zonas con sus nombres en el idioma del usuario la lee Studio del registro, no el residente (cargaría `tzres.dll`). El residente solo comprueba que la clave existe.
    - Se elige en Studio (buscando por ciudad, sin tildes, o por desfase). El menú del widget («Zona horaria: Lima…») abre Studio con esa copia elegida (`--focus`, o `COPY_FOCUS` si ya está abierto) en vez de otra ventana propia como «Ciudad…».
  - **Cachés de red sin uso** (hecho, probado): al cargar los widgets se borran las de `%LOCALAPPDATA%\Harusaka\red` que no usa ninguna fuente, si tienen más de 2 min (un hijo puede estar escribiendo).
  - **Escalado** (hecho, probado el 20-12-2026 a 100 → 125 → 150 → 100 % con Harusaka en marcha): la escala se lee del monitor principal (`GetDpiForMonitor`) y no de `GetDpiForSystem`, que se queda con la del inicio de sesión. Al cambiarla (`WM_DPICHANGED`, `WM_DISPLAYCHANGE`), Harusaka rehace el dibujo, los widgets y el icono de la bandeja sin reiniciarse. La ventana de «Ciudad…» usa la escala de su monitor. Las posiciones de `escritorio.json` se guardan con la escala en que se colocaron (`escala`) y cada carga las convierte desde ella: sin eso, los widgets, al crecer, se solapaban. Cada widget se ancla al borde más cercano de su monitor (el monitor entero, no la zona de trabajo: el usuario tiene la barra arriba y widgets debajo de ella), para que los de la derecha no se salgan de la pantalla, y nunca se convierte desde una posición ya convertida, para que volver a la escala de antes los deje en su píxel exacto. Un cambio de escala con un menú o un aviso de Harusaka abierto se aplica al cerrarlo (antes se perdía; lo mismo con la recarga tras instalar y las órdenes de Studio). Comprobado: widgets, buscador (840 px de ancho = 560 × 1,5) y «Ciudad…» nítidos y a su tamaño; al volver al 100 %, todo en su sitio. Probado también un escritorio con widgets en las cuatro esquinas: ninguno se sale ni se solapa.
  - **Studio más ligero en disco** (hecho, medido el 20-12-2026): WebView2 sin actualizar componentes ni caché de sombreadores, caché de disco de 1 MB, y al abrir se borran restos que Studio no usa (filtros de anuncios, voz, separación silábica…). Tanda alterna (Studio abierto 12 s, el binario anterior y el nuevo): memoria igual, 86,2 y 86,8 MB antes, 85,3 y 82,6 MB ahora (conjunto de trabajo privado de los 7 procesos). En disco, el perfil se queda en 6,6 MB; con el anterior crecía (8,5 → 9,8 MB en dos aperturas, y 37 MB tras unos días, sobre todo por componentes que WebView2 descarga solo).
  - Medido el 20-12-2026 (tanda alterna main `2d79b20` / rama, 1 reloj + 1 monitor + buscador cerrado, conjunto de trabajo privado a los 60 s): main 4.860 y 4.904 KB, 2,00 y 1,85 M ciclos/s; rama 4.820 y 4.788 KB, 1,83 y 2,01 M ciclos/s. Los mismos 40 módulos: **sin coste**. Binarios: `harusaka.exe` 798.208 B (+14 KB), `harusaka-studio.exe` 522.240 B (+34 KB). Sin dependencias nuevas (característica `Win32_System_Time` en el motor y `Win32_System_Registry` en Studio).
  - **Apilado** (hecho, probado): las copias que nunca se movieron se apilaban a la derecha sin mirar las demás y, a 150 %, el Reloj mundial pisaba el monitor de sistema. Ahora el apilado esquiva las colocadas a mano: baja por debajo de ellas o pasa a la columna siguiente (y si no queda sitio en toda la pantalla, arriba a la derecha, como antes).


## En curso
- **Instalable** (rama `instalable`, 20-12-2026): que Harusaka se pueda usar a diario y compartir.
  - **Iniciar con Windows** (hecho, probado): interruptor en Studio > Ajustes. Lo escribe el residente en `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (sin administrador; Windows lo enseña en Configuración > Aplicaciones > Inicio), apuntando a este `harusaka.exe`. Una entrada que apunta a otra copia cuenta como apagado.
  - **Instalador** (siguiente): para el usuario, sin administrador. Copia Harusaka y Studio a la carpeta de programas del usuario, acceso en el menú Inicio, asociación de `.hwidget` y desinstalación desde Configuración > Aplicaciones.
- Pendiente en Studio: botón «Usar mi ubicación» (servicio de ubicación de Windows, con su permiso; nunca adivinarla por la IP); peso aproximado de cada widget en la Galería; el fondo real del escritorio en la miniatura (hoy un degradado).

## Siguiente, en orden
1. **Prueba de memoria de unas 3 h** (se lanza cuando el usuario deje la PC): 2 relojes + 1 monitor + buscador cerrado, una muestra cada 15 min. 8 h es más de lo necesario: basta ver si los bytes privados siguen quietos tras los escalones o siguen subiendo. Resuelve la pregunta abierta de la prueba de 1 h (18-12-2026, ver `CLAUDE.md`, P5): los bytes privados subieron +812 KB a escalones y se quedaron quietos los últimos 15 min, sin que creciera el conjunto de trabajo privado. Si se estabilizan, es el montón; si siguen subiendo, es una fuga, y entonces se busca la causa con UMDH (herramientas de depuración de Windows: dos instantáneas del montón separadas 1 h dicen qué pila reservó lo que sobra).
2. **Más widgets** (paso grande A), propuesto en este orden (20-12-2026). **En pausa hasta que el usuario decida el aspecto**:
   1. **Notas rápidas**: widget de acción como el buscador (atajo, campo de texto, guardado en disco). Decisiones del usuario pendientes: el atajo (propuesto Alt+N), una nota o varias, y si además puede quedarse en el escritorio como un pósit.
   2. **Calendario**: el mes en cuadrícula con el día de hoy; necesita un componente `grid` y usa el proveedor `time`. Los eventos (Outlook, Google) necesitan cuentas e internet: más adelante.
   3. **Música que suena**: canción, artista y botones. Windows lo da con WinRT (`GlobalSystemMediaTransportControlsSessionManager`), que puede pesar en el residente: medirlo antes de comprometerse.

## Medidas que necesitan otro equipo o cambiar la pantalla
- Monitor en el que aparece el buscador (el del ratón), con dos monitores.
- Glass (fondo estático y animado) en monitores secundarios: hoy solo el principal; un widget en otro monitor usa el panel liso. Se hace cuando haya un equipo con dos monitores para probarlo (el usuario no tiene segundo monitor).
- Escalado con dos monitores de escalas distintas (hoy se usa la del principal para todos).

## Fuera del código
- Firma de código, por Smart App Control.
- Comprobar la marca «Harusaka» en INDECOPI.

## Fase 3 (más adelante)
- Instalador de Harusaka que asocie `.hwidget` con `harusaka.exe`, para instalar widgets con doble clic. Hoy hay que abrirlos con Harusaka a mano, arrastrarlos sobre el ejecutable o usar «Instalar widget…».
- Galería estilo Workshop:
  - Instalar con un clic.
  - Actualizaciones automáticas.
  - Vista previa y etiquetas.
  - Autor y licencia en el manifiesto.
  - Permisos visibles antes de instalar (el diálogo de instalación ya enumera los dominios de red; en la galería, también antes de descargar).
  - Índice inicial en un repositorio de GitHub, sin servidor propio.
  - El crédito del creador, siempre visible.
