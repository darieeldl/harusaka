# Próximos pasos

## Hecho
- Prototipo 0: reloj en una ventana con capas, Direct2D por software.
- Prototipo 1: el reloj descrito en `widget.json`, planificador central y repintado por región.
- Prototipo 2: bandeja del sistema, recarga e instancia única.
- Prototipo 3: varios widgets, proveedor `system`, componentes `bar` y `ring`.
- Prototipo 4: panel glass con el fondo de escritorio desenfocado; se actualiza al cambiar el fondo desde Configuración.
- Prototipo 5: buscador de apps y web con Alt+Shift+Espacio (widget de acción: `action`, `input`, `list`, proveedor `apps`). Leer y abrir apps lo hacen procesos hijo de corta vida, única excepción a «un solo proceso residente»: el Shell y la Store cargan bibliotecas que Windows no descarga. Los hijos no activan la detección de instancia única y solo abren un identificador que esté en la lista de apps (o una URL `https://`), no texto libre (ver `CLAUDE.md`).
- Aviso al abrir una segunda copia (dice dónde está la que ya está en marcha). Si el atajo de un widget de acción está ocupado, el aviso dice que el widget se cargó sin atajo, no que no se pudo cargar.
- Medidas del buscador (18-12-2026): con el buscador cerrado no hay coste en memoria ni en CPU (comparado con el binario anterior en la misma tanda); 20 usos seguidos sin ventanas olvidadas ni subida del conjunto de trabajo; el atajo ocupado se avisa y lo demás sigue. Prueba de memoria de 1 h hecha (queda una pregunta abierta: ver «Siguiente», punto 1).

## Siguiente, en orden
1. **Prueba de memoria de 8 h** (pendiente; se lanza cuando el usuario avise, con la PC libre, p. ej. de noche): 2 relojes + 1 monitor + buscador cerrado, una muestra cada 15 min. Resuelve la pregunta abierta de la prueba de 1 h (18-12-2026, ver `CLAUDE.md`, P5): los bytes privados subieron +812 KB a escalones y se quedaron quietos los últimos 15 min, sin que creciera el conjunto de trabajo privado. Si se estabilizan, es el montón; si siguen subiendo, es una fuga, y entonces se busca la causa con UMDH (herramientas de depuración de Windows: dos instantáneas del montón separadas 1 h dicen qué pila reservó lo que sobra).
2. **Widgets empaquetados (`.hwidget`, zip).** Es lo que permite compartir widgets y la base de la galería. **Dependencia `zip` aceptada (18-12-2026):** +137 KB de binario y RAM solo mientras se lee un paquete; además `CLAUDE.md` pide bibliotecas probadas para la entrada de terceros. Detalles del coste en Fase 3.
3. **Mejoras del buscador:** iconos de las apps (sin pintar bitmaps con Direct2D, que cuesta ~1,7 MB), apps recientes, mover el cursor dentro del texto, ajustar el alto de la ventana a los resultados.
4. **Glass con fondos animados** (Wallpaper Engine): el panel solo lee el fondo estático de Windows y puede no coincidir con lo que se ve. Idea: captura única, reducida, de la pantalla detrás de cada widget, con actualización lenta opcional.

## Medidas que necesitan otro equipo o cambiar la pantalla
- Monitor en el que aparece el buscador (el del ratón), con dos monitores.
- Escalado al 125 % y al 150 %.

## Fuera del código
- Firma de código, por Smart App Control.
- Comprobar la marca «Harusaka» en INDECOPI.

## Fase 3 (más adelante)
- Formato `.hwidget` empaquetado. Coste medido el 18-12-2026 (rama de prueba, sin integrar): el crate `zip` 9.10 sin funciones por defecto, solo con `deflate-flate2` y `flate2` con `rust_backend` (`miniz_oxide`, Rust puro), sube el binario **+137 KB** (404.992 → 545.280 B). Arrastra `flate2`, `miniz_oxide`, `crc32fast`, `indexmap`, `typed-path`, `getrandom`, `zeroize` y `memchr`. En memoria solo cuesta mientras se lee un paquete. Leer con `enclosed_name()` (rechaza `..` y rutas absolutas) y con límites de número de archivos y de tamaño antes de descomprimir. Windows no ofrece otra vía sin cargar el Shell, y escribir un lector de zip propio va contra la regla de usar bibliotecas probadas para la entrada de terceros. Aceptado: ver «Siguiente», punto 2.
- Galería estilo Workshop:
  - Instalar con un clic.
  - Actualizaciones automáticas.
  - Vista previa y etiquetas.
  - Autor y licencia en el manifiesto.
  - Permisos visibles antes de instalar.
  - Índice inicial en un repositorio de GitHub, sin servidor propio.
  - El crédito del creador, siempre visible.
