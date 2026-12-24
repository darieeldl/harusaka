# Tu primer widget

[English](first-widget.md) · **Español**

Un widget de Harusaka es un archivo de texto, `widget.json`: dice qué datos
usa y cómo se dibujan. No hay que programar ni compilar nada. Esta guía hace
un reloj en unos minutos; la referencia completa es el
[formato `.hwidget`, versión 1](hwidget-v1.md).

> **¿Prefieres no escribir archivos?** En Harusaka Studio, «Widgets» > «Crear
> widget» hace lo mismo con clics, y también prepara el archivo para compartir.
> Su botón «Código e IA» enseña el archivo junto al dibujo y prepara las
> instrucciones para pedírselo a tu IA.
> Esta guía es para hacerlo a mano, con todo lo que admite el formato.

## 1. Crea la carpeta

1. Pulsa Win + R, escribe `%APPDATA%\Harusaka\widgets` y pulsa Intro. Es la
   carpeta donde viven tus widgets: cada subcarpeta es uno.
2. Crea dentro una carpeta nueva, por ejemplo `mi-reloj`.
3. Dentro de ella, crea un archivo `widget.json` con cualquier editor de texto
   (el Bloc de notas sirve; [Visual Studio Code](https://code.visualstudio.com)
   te marca los fallos de JSON mientras escribes).

## 2. Escribe el widget

Copia esto en `widget.json` y guarda:

```json
{
  "format": 1,
  "id": "dev.tunombre.mi-reloj",
  "name": "Mi reloj",
  "version": "1.0.0",
  "description": "La hora y la fecha.",
  "author": "Tu nombre",
  "size": { "w": 260, "h": 120 },
  "data": {
    "now": { "provider": "time", "every": "1m" }
  },
  "ui": {
    "type": "column",
    "children": [
      { "type": "text", "value": "{{now.hh}}:{{now.mm}}", "style": "display" },
      { "type": "text", "value": "{{now.date_long}}", "style": "caption" }
    ]
  }
}
```

Harusaka lo ve al guardar: en un momento aparece en el escritorio, sin
reiniciar nada. Arrástralo adonde quieras.

Qué es cada parte:

- `data` declara de dónde salen los datos. Aquí, una fuente llamada `now` con
  la hora, que se actualiza cada minuto (`"1m"`).
- `ui` dice cómo se dibuja: una `column` (columna) con dos textos.
- `{{now.hh}}` se sustituye por la hora de la fuente `now`. Así se usa
  cualquier dato: `{{fuente.campo}}`.
- `style` es el tamaño y el peso del texto: `display` (grande), `title`,
  `body` (el normal, si no pones ninguno) y `caption` (pequeño y atenuado).

## 3. Cámbialo y guarda

Cada vez que guardas, Harusaka recarga el widget. Prueba:

- Añadir los segundos: cambia `"every": "1m"` por `"1s"` y pon un tercer
  texto con `"{{now.ss}}"`. Para que vaya al lado de la hora, mete los dos
  en una `row` (fila):

  ```json
  { "type": "row", "children": [
    { "type": "text", "value": "{{now.hh}}:{{now.mm}}", "style": "display" },
    { "type": "text", "value": "{{now.ss}}", "style": "caption" }
  ]}
  ```

- Medir el equipo: añade una fuente `"sys": { "provider": "system", "every": "2s" }`
  y una barra `{ "type": "bar", "value": "{{sys.cpu}}" }` (uso de la CPU,
  de 0 a 100). `ring` dibuja un anillo con un texto en el centro:
  `{ "type": "ring", "value": "{{sys.mem}}", "label": "{{sys.mem}}%" }`.

- Darle color: añade `"color"` a un texto, una barra o un anillo, con un
  nombre (`"accent"`, `"good"`, `"warn"`, `"bad"` o `"muted"`; el tono lo
  pone Harusaka, así combina con todo). O que cambie según el dato: con
  `"color": { "when": [ { "above": 90, "color": "bad" } ] }` la barra de la CPU
  se pone roja si pasa del 90 %. Detalles en el
  [§3 del formato](hwidget-v1.md#color-colores-con-nombre-y-condiciones).

- Poner una imagen: guarda un PNG en la carpeta `assets/` del widget y
  añade `{ "type": "image", "src": "assets/sol.png", "w": 48, "h": 48 }`.
  Para un GIF, añádelo en Harusaka Studio, que lo convierte a PNG animado.
  Dibújala al doble de tamaño o más, para que se vea nítida con la pantalla
  escalada. Con `"color": "accent"`, un icono blanco toma el color de
  Harusaka. Detalles en el [§3 del formato](hwidget-v1.md#image).

Los campos de cada proveedor están en el [§4 del formato](hwidget-v1.md#4-proveedores-de-datos).

### Si algo está mal

Si el archivo tiene un error, Harusaka lo avisa con la línea y la columna, y
el widget sigue como estaba hasta que lo arregles. Por ejemplo:

```
C:\Users\…\widgets\mi-reloj\widget.json, línea 14, columna 9:
JSON no válido: falta una "," entre las claves, o "}" para cerrar el objeto
```

Los fallos más comunes:

- Una coma de menos entre dos claves o dos elementos, o una de más antes de
  `}` o `]`.
- Comillas simples (`'hola'`): en JSON van dobles (`"hola"`).
- Comentarios (`// …`): JSON no los admite.
- Un dato que no existe (`{{now.minutos}}` en vez de `{{now.mm}}`): el
  aviso dice qué campos hay.

## 4. Reglas que conviene saber

- `id` identifica el widget para siempre: es tu nombre o dominio al revés y
  el del widget, con minúsculas, cifras, `-` y `_` (`dev.tunombre.mi-reloj`).
  No lo cambies entre versiones: así una versión nueva sustituye a la
  anterior al instalarla.
- `version` son tres números (`1.0.0`). Súbela cuando compartas un cambio:
  `1.0.1` para un arreglo, `1.1.0` para algo nuevo.
- `name` es lo que se ve en la galería (hasta 64 caracteres).
- Los nombres de las fuentes (`now`, `sys`) llevan solo letras sin tildes,
  cifras y `_`.
- `size` va en píxeles a escala 100 %, de 40 a 1600; Harusaka lo escala
  según la pantalla.
- Un widget solo puede conectarse a internet con el proveedor `http-json` y
  a los dominios que declare en `permissions` (ver el ejemplo del clima,
  `examples/weather`). Quien lo instale verá esa lista antes de aceptar.
- `description`, `author`, `license` y `homepage` son opcionales, pero
  ayudan a quien lo encuentre en la galería.

### En más de un idioma

Escribe el widget en un idioma, en inglés si puedes, y añade los demás en
`translations`: cada texto original y cómo se dice en ese idioma.

```json
"translations": {
  "es": {
    "My clock": "Mi reloj",
    "The time and the date.": "La hora y la fecha."
  }
}
```

Quien use Harusaka en español verá los textos en español, y los demás, los
originales. Las fechas ya siguen el idioma solas.

## 5. Compártelo

Un widget se comparte como archivo `.hwidget`, un zip con la carpeta:

1. Añade a la carpeta un `preview.png`: una captura del widget (por ejemplo
   con Win + Mayús + S, ajustada al borde del widget), de hasta 1 MB. La
   captura trae en las esquinas lo que había detrás del widget; para dejarlas
   transparentes, como en Harusaka, usa la herramienta del catálogo
   [`redondear-vista-previa.ps1`](https://github.com/darieeldl/harusaka-widgets/blob/main/herramientas/redondear-vista-previa.ps1):

   ```powershell
   .\redondear-vista-previa.ps1 -Carpeta C:\ruta\a\mi-reloj
   ```
2. En PowerShell, dentro de la carpeta del widget:

   ```powershell
   Compress-Archive -Path widget.json, preview.png -DestinationPath ..\mi-reloj.zip
   Rename-Item ..\mi-reloj.zip mi-reloj.hwidget
   ```

   Si usas imágenes, añade también `assets` a la lista de `-Path`.
3. Quien reciba `mi-reloj.hwidget` lo instala con doble clic. Harusaka le
   enseña el nombre, el autor, la descripción y a qué sitios se conecta antes
   de instalarlo.

Para ponerlo en la galería de Studio, para todos, proponlo en el
[catálogo de widgets](https://github.com/darieeldl/harusaka-widgets).

## Más

- Ejemplos completos: [examples/](../examples/) (reloj, monitor del sistema,
  clima con ajustes de ciudad y unidades, reloj mundial y buscador).
- Ajustes por copia (ciudad, unidades, zona horaria): [§4.2 del formato](hwidget-v1.md).
- Todo lo que admite el formato y sus límites: [hwidget-v1.md](hwidget-v1.md).
