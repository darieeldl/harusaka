# Próximos pasos

## Hecho
- Prototipo 0: reloj en una ventana con capas, Direct2D por software.
- Prototipo 1: el reloj descrito en `widget.json`, planificador central y repintado por región.
- Prototipo 2: bandeja del sistema, recarga e instancia única.
- Prototipo 3: varios widgets, proveedor `system`, componentes `bar` y `ring`.
- Prototipo 4: panel glass con el fondo de escritorio desenfocado; se actualiza al cambiar el fondo desde Configuración.
- Prototipo 5: buscador de apps y web con Alt+Shift+Espacio (widget de acción: `action`, `input`, `list`, proveedor `apps`). Leer y abrir apps lo hacen procesos hijo de corta vida, única excepción a «un solo proceso residente»: el Shell y la Store cargan bibliotecas que Windows no descarga. Los hijos no activan la detección de instancia única y solo abren un identificador que esté en la lista de apps (o una URL `https://`), no texto libre (ver `CLAUDE.md`).

## Pendiente
- Glass con fondos animados (Wallpaper Engine): el panel solo lee el fondo estático de Windows y puede no coincidir con lo que se ve. Idea: captura única, reducida, de la pantalla detrás de cada widget, con actualización lenta opcional.
- Buscador, mejoras: iconos de las apps (sin pintar bitmaps con Direct2D, que cuesta ~1,7 MB), apps recientes, mover el cursor dentro del texto, ajustar el alto de la ventana a los resultados.
- Prueba larga de memoria (1 h, 2 relojes + 1 monitor), con un registro cada 5 minutos. Para cuando no se esté usando la PC.
- Buscador, medidas pendientes:
  - CPU en reposo con el buscador cerrado y después de usarlo (debería seguir ≈ 0: sin temporizadores nuevos).
  - Repetir la memoria con ~20 usos seguidos (la tanda del P5 fueron 5) y comparar con main en la misma tanda.
  - Fallo de `RegisterHotKey` cuando otra app ya tiene Alt+Shift+Espacio: que se avise y lo demás siga funcionando.
  - Monitor en el que aparece el panel (el del ratón) con dos monitores.
  - Escalado al 125 % y al 150 %.
- Aviso cuando se abre una segunda copia.
- Firma de código, por Smart App Control.
- Comprobar la marca «Harusaka» en INDECOPI.

## Fase 3 (más adelante)
- Formato `.hwidget` empaquetado.
- Galería estilo Workshop:
  - Instalar con un clic.
  - Actualizaciones automáticas.
  - Vista previa y etiquetas.
  - Autor y licencia en el manifiesto.
  - Permisos visibles antes de instalar.
  - Índice inicial en un repositorio de GitHub, sin servidor propio.
  - El crédito del creador, siempre visible.
