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
- Proveedor de red `http-json` (probado a mano, sin coste para quien no lo usa): clima y otros datos de internet, con permisos por dominio (`permissions.network`) que se enseñan al instalar. La petición la hace un proceso hijo (`--fetch`) con WinHTTP; el residente solo lee una caché pequeña en disco. Ejemplo: `examples/weather` (Open-Meteo, sin clave; ciudad fija por ahora, ver «Siguiente»).

## En curso
- Nada. Siguiente: elegir entre los puntos de abajo.

## Siguiente, en orden
1. **Prueba de memoria de unas 3 h** (pendiente; se lanza cuando el usuario deje la PC): 2 relojes + 1 monitor + buscador cerrado, una muestra cada 15 min. 8 h es más de lo necesario: basta ver si los bytes privados siguen quietos tras los escalones o siguen subiendo. Resuelve la pregunta abierta de la prueba de 1 h (18-12-2026, ver `CLAUDE.md`, P5): los bytes privados subieron +812 KB a escalones y se quedaron quietos los últimos 15 min, sin que creciera el conjunto de trabajo privado. Si se estabilizan, es el montón; si siguen subiendo, es una fuga, y entonces se busca la causa con UMDH (herramientas de depuración de Windows: dos instantáneas del montón separadas 1 h dicen qué pila reservó lo que sobra).
2. **Ajustes por copia** (p. ej. dos relojes con zonas horarias distintas; las copias ya existen, ver «Hecho»): amplía el formato (ajustes que declara el widget y que usan sus fuentes) y el proveedor `time`. Se diseña aparte, junto con Studio.
   - **Elegir la ciudad del clima** (pedido por el usuario, 19-12-2026): hoy el ejemplo trae Madrid fija en la URL. Cada copia debe poder tener su ciudad: un ajuste que declara el widget (p. ej. latitud y longitud) y que se sustituye en la `url`, elegido en Studio buscando la ciudad por nombre (el buscador de ciudades de Open-Meteo, `geocoding-api.open-meteo.com`, lo usaría Studio, no el residente). El nombre que se ve en el widget sale del mismo ajuste.
3. **Harusaka Studio** (galería y ajustes). Decidido con el usuario (19-12-2026): un programa aparte con tecnología web (WebView2), que para el usuario es una sola app con Harusaka: se abre desde la bandeja, no gasta nada cerrado y unos 100–150 MB solo mientras está abierto. Antes de programarlo, enseñar al usuario 2 o 3 maquetas visuales para elegir.

## Medidas que necesitan otro equipo o cambiar la pantalla
- Monitor en el que aparece el buscador (el del ratón), con dos monitores.
- Glass (fondo estático y animado) en monitores secundarios: hoy solo el principal; un widget en otro monitor usa el panel liso. Se hace cuando haya un equipo con dos monitores para probarlo (el usuario no tiene segundo monitor).
- Escalado al 125 % y al 150 %.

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
