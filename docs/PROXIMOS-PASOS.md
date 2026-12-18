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

## Siguiente, en orden
1. **Prueba de memoria de 8 h** (pendiente; se lanza cuando el usuario avise, con la PC libre, p. ej. de noche): 2 relojes + 1 monitor + buscador cerrado, una muestra cada 15 min. Resuelve la pregunta abierta de la prueba de 1 h (18-12-2026, ver `CLAUDE.md`, P5): los bytes privados subieron +812 KB a escalones y se quedaron quietos los últimos 15 min, sin que creciera el conjunto de trabajo privado. Si se estabilizan, es el montón; si siguen subiendo, es una fuga, y entonces se busca la causa con UMDH (herramientas de depuración de Windows: dos instantáneas del montón separadas 1 h dicen qué pila reservó lo que sobra).
2. **Varias copias del mismo widget** (p. ej. dos relojes con zonas horarias distintas). Instalar dos veces el mismo `id` sustituye, a propósito: así se actualiza. Las copias salen de colocar el mismo widget varias veces. Hoy los widgets no responden al ratón y se apilan solos a la derecha, así que va en pasos:
   1. **Archivo de escritorio** `%APPDATA%\Harusaka\escritorio.json`: qué copias hay de cada widget y dónde está cada una. Sin archivo, una copia de cada widget apilada como hasta ahora. Un widget recién instalado se añade al final; una copia de un widget que ya no existe se descarta.
   2. **Menú con clic derecho sobre el widget:** «Añadir otra copia» y «Quitar esta copia». Con la última copia, «Quitar widget» lo desinstala, con confirmación (cubre el punto 4). Los widgets de acción no tienen copias.
   3. **Mover arrastrando:** cada copia guarda su posición. Si queda fuera de los monitores (p. ej. se desconectó uno), vuelve a apilarse.
   4. **Ajustes por copia** (p. ej. la zona horaria de un reloj): amplía el formato (ajustes que declara el widget y que usan sus fuentes) y el proveedor `time`. Se diseña aparte, junto con Studio.
3. **Detalles del buscador que faltan:** seleccionar texto (Shift+flechas, Ctrl+A) y copiar; borrar una app de recientes; que los iconos aparezcan ya en la primera apertura (hoy, la primera vez, mientras se crea la caché, salen sin icono).
4. **Detalles del glass animado:** guardar la última captura en disco para tenerla al arrancar con las ventanas ya abiertas (hoy el panel es liso hasta la primera); monitores secundarios (como con el fondo estático, solo el principal).

## Medidas que necesitan otro equipo o cambiar la pantalla
- Monitor en el que aparece el buscador (el del ratón), con dos monitores.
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
  - Permisos visibles antes de instalar (el diálogo de instalación ya existe; falta enseñar la red cuando haya `http-json`).
  - Índice inicial en un repositorio de GitHub, sin servidor propio.
  - El crédito del creador, siempre visible.
