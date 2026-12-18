# Próximos pasos

## Hecho
- Prototipo 0: reloj en una ventana con capas, Direct2D por software.
- Prototipo 1: el reloj descrito en `widget.json`, planificador central y repintado por región.
- Prototipo 2: bandeja del sistema, recarga e instancia única.
- Prototipo 3: varios widgets, proveedor `system`, componentes `bar` y `ring`.
- Prototipo 4: panel glass con el fondo de escritorio desenfocado; se actualiza al cambiar el fondo desde Configuración.

## Pendiente
- Glass con fondos animados (Wallpaper Engine): el panel solo lee el fondo estático de Windows y puede no coincidir con lo que se ve. Idea: captura única, reducida, de la pantalla detrás de cada widget, con actualización lenta opcional.
- Buscador con atajo de teclado.
- Prueba larga de memoria, con un registro cada 5 minutos.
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
