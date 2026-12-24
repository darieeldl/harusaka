# Formato `.hwidget` — versión 1

> Estado: **estable** desde el 20-12-2026 (Harusaka 0.3.0). Las versiones
> futuras de Harusaka seguirán leyendo los widgets del formato 1: lo nuevo
> solo se añade, sin cambiar ni quitar lo que hay (ver §8).
> Este documento describe el formato, no el motor; el formato, el SDK y los
> ejemplos se distribuyen con licencia Apache-2.0 (ver `examples/LICENSE`).

Un widget de Harusaka es **declarativo**: describe qué datos necesita y cómo
se dibujan, y el motor se encarga de todo lo demás (pedir los datos, decidir
cuándo despertar, dibujar y repintar solo lo que cambia). Un widget no
ejecuta código.

## 1. Paquete

Un `.hwidget` es un archivo **zip** con esta estructura:

```
mi-widget.hwidget
├── widget.json     obligatorio: manifiesto, datos y UI
├── preview.png     obligatorio: vista previa para la galería de Studio
└── assets/         opcional: imágenes y otros recursos de solo lectura
```

- `widget.json` va en UTF-8 (se tolera BOM).
- Las rutas a recursos son relativas al paquete y deben empezar por `assets/`.
  No se admiten `..`, rutas absolutas ni enlaces.
- Durante el desarrollo el motor también acepta una carpeta descomprimida con
  la misma estructura (así se carga `examples/clock`). Al guardar su
  `widget.json`, el motor lo vuelve a cargar, y un error dice la línea y la
  columna (ver `docs/primer-widget.md`).
- `preview.png` es una imagen PNG de hasta 1 MB, idealmente una captura del
  widget a su tamaño en 96 ppp.

### Reglas del zip

Un paquete viene de terceros, así que se comprueba entero antes de escribir
nada; si algo falla, no se instala nada y se avisa con el motivo.

- Solo se admiten `widget.json`, `preview.png` y la carpeta `assets/` con lo
  que tenga dentro (hasta 8 niveles de carpetas). Cualquier otro archivo
  rechaza el paquete, en vez de ignorarse.
- Cada nombre usa solo letras y cifras ASCII, `.`, `-` y `_` (hasta 64
  caracteres), y no empieza ni acaba en punto. Tampoco puede ser un nombre de
  dispositivo de Windows (`con`, `nul`, `com1`…), con o sin extensión. Esto
  excluye `..`, rutas absolutas, unidades (`C:`) y flujos de NTFS (`a:b`).
  Como separador vale `/` y también `\`, que es lo que escribe
  `Compress-Archive` en Windows PowerShell 5.1.
- No se admiten enlaces, entradas cifradas ni dos nombres que solo difieren
  en mayúsculas.
- Compresión: sin comprimir o deflate.
- Los límites de tamaño (§7) se cuentan al descomprimir, no según lo que
  declara el zip: una «bomba zip» se corta en cuanto pasa del límite.

### Instalar

Instalar un `.hwidget` es descomprimirlo en la carpeta de widgets. El motor
residente sigue leyendo carpetas: nunca abre un zip.

- Se instala abriendo el archivo con `harusaka.exe` (doble clic: el
  instalador de Harusaka asocia `.hwidget`; o arrastrarlo sobre el ejecutable) o desde «Instalar widget…» en
  el menú de la bandeja. Lo hace un proceso hijo de corta vida
  (`harusaka.exe --install [archivo]`), que no pasa por la detección de
  instancia única.
- El hijo comprueba el paquete, lo descomprime en
  `%APPDATA%\Harusaka\instalando` (fuera de la carpeta de widgets, para que
  una recarga no lo vea a medias) y pide confirmación con el nombre, la
  versión y el `id`.
- La carpeta destino se llama como el `id`. Si ya hay un widget con el mismo
  `id` (en cualquier subcarpeta), se sustituye en su sitio, y el diálogo lo
  dice con la versión anterior. La versión anterior se aparta con un cambio de
  nombre y solo se borra cuando la nueva ya está en su sitio. Si eso falla,
  la anterior vuelve a su lugar.
- Al terminar, el hijo pide al residente que recargue los widgets; si no está
  en marcha, lo arranca. Un widget de acción no se ve al instalarlo, así que
  el hijo dice con qué atajo se abre.

### Carpeta de widgets

Los widgets instalados viven en `%APPDATA%\Harusaka\widgets`, una subcarpeta
por widget, cada una con su `widget.json`. Si la carpeta no existe, el motor
la crea al arrancar con el reloj y el buscador de ejemplo; si existe (aunque
esté vacía) no la toca.

- Se cargan por orden alfabético de subcarpeta, hasta 32 widgets (§7). Los
  archivos sueltos se ignoran.
- Cada widget se carga por separado: si uno falla (JSON roto, componente
  desconocido, límite superado, subcarpeta sin `widget.json`), se avisa con la
  ruta y el motivo, y los demás se cargan igual.
- Cada copia de un widget tiene su propia ventana. Las que nunca se han
  movido se apilan de arriba abajo en el borde derecho del área de trabajo
  del monitor principal, a 24 px del borde y con 16 px de separación entre
  ellas; si no caben, se abre otra columna a la izquierda.
- Un widget de escritorio se puede colocar varias veces (p. ej. dos relojes).
  Las copias y su posición se guardan en `escritorio.json`, dentro de la
  carpeta de widgets:

  ```json
  {"bloqueado": true, "copias": [{"widget": "clock", "x": 1650, "y": 40}, {"widget": "clock"}]}
  ```

  `widget` es el nombre de la subcarpeta; `x` e `y`, la esquina superior
  izquierda en píxeles de pantalla (sin ellas, la copia va en la pila).
  `bloqueado` (opcional, `false` si falta) impide moverlos arrastrando. `fondo`
  (opcional, en cada copia, de 0 a 100; 100 si falta) es cuánto se ve el panel
  de esa copia: el tinte, el borde y el fondo desenfocado; el contenido se pinta
  siempre entero. `tono` (opcional, en cada copia: `"oscuro"`, el de por
  defecto, o `"claro"`) es el tema de su panel (§5). `panel` (opcional, en cada
  copia, `"#RRGGBB"`) es un color liso en vez del cristal; con él, `tono` no
  cuenta. `degradado` (opcional, con `panel`; desde Harusaka 0.19.0:
  `{"hasta": "#RRGGBB", "hacia": "abajo"}`) pasa de ese color a otro. `hacia` es
  `abajo`, `arriba`, `derecha`, `izquierda`, `abajo-derecha`,
  `abajo-izquierda`, `arriba-derecha`, `arriba-izquierda`, `afuera` (del centro
  al borde) o `adentro`. `fondo_igual` (opcional)
  hace que cambiar el fondo, el tono o el color en una copia los cambie en todas. `nota`
  (en las copias de un widget con `note`, §3) es el número de su nota. `color` (opcional, `"#RRGGBB"`) es el color de
  Harusaka, el de barras y anillos; sin él, Sakura (`#E0709A`). Un widget sin ninguna copia es uno recién instalado y
  recibe una al final; las
  copias de un widget que ya no está se descartan; las de uno que no se pudo
  leer se conservan. Hasta 32 copias en total (§7). Si el archivo no existe,
  una copia de cada widget; si está roto, se avisa y se empieza de nuevo. Con
  la carpeta de un solo widget (desarrollo) no se escribe y las copias duran
  hasta salir.
- Con el ratón, sobre un widget de escritorio:
  - **Arrastrar** lo mueve; al soltarlo se guarda su posición y el panel toma
    el fondo de su nuevo sitio. Las copias apiladas suben a ocupar el hueco.
    Una posición guardada fuera de los monitores (p. ej. uno desconectado)
    vuelve a la pila.
  - Mientras se arrastra, se **pega** (a menos de 10 px) a los bordes del
    área de trabajo de su monitor, justo en el borde o a 24 px como la pila,
    y a los widgets que tenga al lado: alineado con sus bordes o a 16 px de
    ellos. Con Alt pulsado no se pega.
  - **Clic derecho** abre un menú con su nombre, «Añadir otra copia» (junto a
    la original si se movió; si no, al final de la pila), «Quitar esta
    copia» (en gris si es la única) y «Quitar widget…», que quita el widget
    con todas sus copias: pide confirmación (diciendo cuántas copias
    desaparecen) y borra su carpeta. Los widgets de acción no tienen copias.
  - «**Fondo**» (en ese menú): panel oscuro o claro, cuánto se ve (entero,
    75, 50 o 25 %, o sin fondo) e «Igual en todos los widgets».
  - «**Bloquear posición**» (en ese menú y en el de la bandeja) deja todos
    los widgets quietos: arrastrar no los mueve, y el clic derecho sigue
    abriendo el menú.
- «Quitar widget» (menú de la bandeja) lista todos los widgets instalados,
  también los de acción, que no tienen ventana; pide confirmación y borra su
  carpeta.
- «Recargar widgets» (menú de la bandeja) vuelve a leer la carpeta entera. Un
  widget que estaba cargado y ahora falla conserva su versión anterior; uno
  nuevo aparece y uno borrado desaparece.
- Para desarrollo se puede pasar otra carpeta como argumento
  (`harusaka.exe C:\ruta`): una carpeta de widgets o la de un solo widget.

## 2. `widget.json`

```json
{
  "format": 1,
  "id": "dev.ana.reloj",
  "name": "Reloj",
  "version": "1.0.0",
  "description": "La hora con segundos.",
  "author": "Ana",
  "license": "Apache-2.0",
  "homepage": "https://github.com/ana/reloj",
  "size": { "w": 260, "h": 120 },
  "data": {
    "now": { "provider": "time", "every": "1s" }
  },
  "ui": { "type": "text", "value": "{{now.hh}}:{{now.mm}}", "style": "display" }
}
```

| Clave         | Tipo    | Obligatoria | Descripción |
|---------------|---------|-------------|-------------|
| `format`      | número  | sí          | Versión del formato: `1`. Un motor rechaza los formatos que no conoce, diciendo que hay que actualizar Harusaka. (El `0` fue el borrador anterior: se sigue leyendo con estas mismas reglas). |
| `id`          | texto   | sí          | Identificador único en notación de dominio invertido (`dev.autor.nombre`): dos o más partes separadas por puntos, con minúsculas ASCII, cifras, `-` y `_`, hasta 100 caracteres. Al instalar es el nombre de la carpeta, por eso solo minúsculas. No cambia entre versiones del widget: así una versión nueva sustituye a la anterior. |
| `name`        | texto   | sí          | Nombre visible, de 1 a 64 caracteres. |
| `version`     | texto   | sí          | Versión del widget: tres números separados por puntos (`1.0.0`, `2.10.3`), sin ceros a la izquierda ni sufijos (`-beta`). Una versión nueva del widget lleva un número mayor. |
| `description` | texto   | no          | Qué hace, en una o dos frases, hasta 280 caracteres. Se ve en la galería y al instalar. |
| `author`      | texto   | no          | Quién lo hizo, hasta 64 caracteres. Se ve en la galería y al instalar. |
| `license`     | texto   | no          | Licencia del widget, hasta 64 caracteres; mejor su identificador SPDX (`MIT`, `Apache-2.0`, `CC-BY-4.0`). |
| `homepage`    | texto   | no          | Página del widget: `https://`, hasta 512 caracteres. La galería la ofrece como enlace. |
| `size`        | objeto  | sí          | `{ "w": …, "h": … }` en píxeles lógicos (96 ppp); el motor escala según los ppp del monitor. |
| `surface`     | texto   | no          | Fondo del widget. Solo `glass` (por defecto): panel translúcido con esquinas redondeadas y borde sutil, con el fondo de escritorio desenfocado detrás. Oscuro o claro (desde Harusaka 0.14.0): lo elige el usuario en cada copia, no el widget. |
| `permissions` | objeto  | no          | Ver §6. Sin esta clave, el widget no tiene acceso a red. |
| `data`        | objeto  | no          | Fuentes de datos con nombre (§4). |
| `settings`    | objeto  | no          | Lo que cada copia puede ajustar, como la ciudad o las unidades (§4.2). |
| `ui`          | nodo    | sí          | Raíz del árbol de componentes (§3). |
| `action`      | objeto  | no          | Lo convierte en **widget de acción** (§3.1): no va en el escritorio, sino que aparece encima con un atajo. Con un `note` (§3) sí va en el escritorio, y el atajo abre la nota. |
| `translations` | objeto | no         | Los textos en otros idiomas (ver abajo). Desde Harusaka 0.16.0. |

Los textos que se enseñan (`name`, `description`, `author`, `license`) no
pueden estar vacíos ni llevar saltos de línea u otros caracteres de control.

**Idiomas.** Harusaka está en inglés o en español, según elija el usuario. Un
widget puede traer sus textos en varios idiomas: los escribe en uno y añade un
diccionario por cada otro, del texto original al traducido.

```json
"name": "Clock",
"translations": {
  "es": { "Clock": "Reloj", "Wind {{wx.wind}}": "Viento {{wx.wind}}" }
}
```

- El idioma es un código en minúsculas (`en`, `es`, `pt-br`). Si no está el del
  usuario, se ve el texto original.
- El texto original va entero y tal cual, con sus plantillas. Se cambia allí
  donde aparezca igual en `name`, `description`, `label`, `value`,
  `placeholder` y los valores de `map` (§4.1); también el nombre de la ciudad
  o la zona por defecto de un ajuste. Lo demás (direcciones, permisos, claves,
  identificadores) no se traduce nunca.
- Un texto traducido cumple los mismos límites que el original.
- Un Harusaka anterior a la 0.16.0 ignora la clave: se ve el texto original.
- Las fechas de `time` van siempre en el idioma de Harusaka.

Conviene escribir el original en inglés, que es el idioma por defecto. La
`preview.png` es una sola.

**Nombres.** Las fuentes de `data`, los campos de `http-json` (§4.1) y los
ajustes de `settings` (§4.2) se nombran con letras ASCII, cifras y `_`, de 1 a
32 caracteres (`now`, `wx`, `temp_max`), porque se usan dentro de las
plantillas.

Las claves desconocidas se ignoran: un widget puede declarar claves que solo
entiende una versión posterior de Harusaka sin dejar de funcionar en las
anteriores (ver §8). Lo que no se ignora es un componente, un estilo, un
proveedor o un tipo de ajuste desconocidos: el widget no se carga y el aviso
dice que puede ser para una versión más nueva de Harusaka.

## 3. Componentes

Cada nodo es un objeto con `"type"`. Los contenedores llevan `"children"`.

| Tipo        | Clase       | Descripción |
|-------------|-------------|-------------|
| `column`    | contenedor  | Apila los hijos (`children`) en vertical. Con `scroll`, se recorre con la rueda del ratón: `true` (solo en la primera de `ui`) recorre lo que no cabe en el alto del widget, y un número (24–1600) es el alto que se ve. No puede ir dentro de `row`, `grid` ni otra con `scroll`, ni llevar una `note`, que ya se recorre sola. Desde Harusaka 0.18.0. |
| `row`       | contenedor  | Coloca los hijos (`children`) en horizontal, alineados por la línea base del texto. |
| `free`      | contenedor  | Cada hijo en su sitio (`x`, `y`). Solo como primer componente. Desde Harusaka 0.17.0. |
| `grid`      | contenedor  | Coloca los hijos (`children`) en `columns` columnas iguales, de ancho completo. Desde Harusaka 0.11.0. |
| `text`      | hoja        | Texto con plantilla (`value`) y estilo (`style`, opcional: `body` si falta; ver §5). |
| `bar`       | hoja        | Barra de progreso de ancho completo (`value` de 0 a 100). |
| `ring`      | hoja        | Anillo de progreso (`value` de 0 a 100) con un texto opcional al centro (`label`). |
| `image`     | hoja        | Imagen PNG de `assets/` (`src`) en una caja de `w × h`. Desde Harusaka 0.11.0. |
| `sparkline` | hoja        | Gráfica de línea de ancho completo con los últimos valores de un campo de `system`. Desde Harusaka 0.11.0. |
| `calendar`  | hoja        | El mes de una fuente `time` (`source`), de ancho completo, con hoy marcado. Desde Harusaka 0.11.0. |
| `button`    | hoja        | Botón redondo con un icono de `assets/` (`icon`) que envía una orden a la música (`do`). Desde Harusaka 0.12.0. |
| `note`      | hoja        | Una nota que escribe el usuario, de ancho completo y alto `h`. Desde Harusaka 0.14.0. |
| `input`     | hoja        | Campo de texto; solo en widgets de acción (§3.1). |
| `list`      | hoja        | Los resultados de una fuente `apps`; solo en widgets de acción (§3.1). |

Otros componentes llegarán en versiones posteriores, sin cambiar estos
(ver §9).

**Plantillas.** Cualquier texto puede contener `{{fuente.campo}}`, que se
sustituye por el valor actual, o `{{settings.ajuste.campo}}` (§4.2). El motor
resuelve las referencias al cargar: una fuente o un campo inexistentes son un
error de carga, no un texto vacío en ejecución. `{{` siempre abre una
referencia: en el formato 1 no se puede escribir `{{` como texto.

### `bar` y `ring`

```json
{ "type": "bar", "value": "{{sys.cpu}}" }
{ "type": "ring", "value": "{{sys.mem}}", "label": "{{sys.mem}}%" }
```

- `value` (obligatorio) es un número fijo de 0 a 100, o exactamente
  `"{{fuente.campo}}"` con un campo **porcentual** (marcados en §4). Un número
  fuera de rango, un texto con algo más que la referencia o un campo que no es
  un porcentaje son errores de carga. En ejecución, un valor que se saliera de
  0–100 se acota, y uno que no se pudo leer se dibuja como 0.
- `bar` ocupa todo el ancho útil del widget (el ancho menos el margen
  interior), así que no puede ir dentro de un `row`, a ninguna profundidad.
  El tema fija su grosor (6 px) y su margen vertical (6 px arriba y abajo).
- `ring` mide 64 px de diámetro con un trazo de 6 px, empieza arriba y avanza
  en el sentido de las agujas del reloj. `label` (opcional) es una plantilla
  que se dibuja centrada con el estilo `caption`.
- Dentro de un `row`, los textos se alinean por la línea base y los anillos se
  centran en vertical.
- Solo se repinta la caja de una barra o un anillo cuyo valor o texto cambió.

### `image`

Desde Harusaka 0.11.0 (un añadido al formato 1, §8: un motor anterior
avisa de que el componente es desconocido y pide actualizar Harusaka).

```json
{ "type": "image", "src": "assets/sol.png", "w": 48, "h": 48 }
{ "type": "image", "src": "assets/clima/{{wx.icono}}.png", "w": 32, "h": 32, "color": "accent" }
```

- `src` (obligatorio): un PNG dentro de la carpeta `assets/` del widget.
  Empieza siempre por `assets/`; luego, de 1 a 4 nombres con letras y cifras
  ASCII, `.`, `-` y `_` (las reglas de los paquetes, §1), y acaba en `.png`.
  Puede llevar campos y ajustes (`{{wx.icono}}`, `{{settings.tema.icono}}`):
  con `map` de `http-json` (§4.1), un código del tiempo se convierte en el
  nombre de su icono. La ruta se comprueba cada vez que cambia; si no cumple
  las reglas o el archivo no existe, el hueco se queda vacío. Las rutas fijas
  se comprueban al cargar el widget, y un archivo que falta es un error.
- `w` y `h` (obligatorios): la caja, de 8 a 256 px lógicos. La imagen se
  ajusta a ella sin deformarse y centrada. Se reduce al tamaño final al
  leerla: dibújala al doble de la caja o más, para que se vea nítida a 150 y
  200 %.
- `color` (opcional, como en `text`, §3, con condiciones incluidas): tiñe la
  imagen de ese color y solo cuenta su forma (su alfa). Así un icono blanco
  sobre transparente toma el color de Harusaka del usuario o el de un aviso.
  Sin `color`, la imagen sale con sus colores.
- `crop` (opcional, desde Harusaka 0.18.0; un motor anterior lo ignora y enseña
  la imagen entera): la imagen llena la caja y se recorta.
  `{ "shape": "circle", "x": 50, "y": 30, "zoom": 1.5 }`
  - `shape` (obligatorio): `square`, `rounded`, `circle`, `flower` o `hexagon`. En
    una caja que no es cuadrada, las tres últimas se estiran.
  - `x` e `y` (0–100, 50 si faltan): qué parte se ve cuando sobra imagen; 0 es la
    izquierda o arriba.
  - `zoom` (1–4, 1 si falta): 1 es lo justo para llenar la caja.
  - `radius` (0–128 px lógicos, 12 si falta): las esquinas de `rounded`.
- Dentro de un `row`, se centra en vertical, como un anillo.
- **Animadas** (desde Harusaka 0.19.0; un motor anterior enseña la primera
  imagen): un PNG animado (APNG), con la extensión `.png`. Harusaka Studio
  convierte los GIF al añadirlos; un `.gif` no vale en el paquete.
  - Hasta 256 × 256 píxeles y 120 fotogramas; si no, es un error.
  - Se mueven a 25 fotogramas por segundo como mucho: los más seguidos se
    juntan y la animación dura lo mismo. Se repite siempre.
  - Los fotogramas de una imagen ocupan hasta 8 MB de memoria, y los de todos
    los widgets, 12 MB. Si no caben, se ven menos fotogramas; sin sitio, la
    imagen se queda quieta en el primero.
  - Solo se mueven mientras se ven: se paran si una ventana las tapa, aunque
    sea en parte, y con la pantalla apagada. El usuario puede dejarlas quietas
    (Studio > Ajustes > Animaciones).
- PNG de hasta 1 MB y 512 × 512 píxeles. Cuentan para el límite de `assets/`
  (§7).

### `button`

Desde Harusaka 0.12.0 (un añadido al formato 1, §8).

```json
{ "type": "button", "icon": "assets/estado-{{musica.playing}}.png", "do": "media.toggle", "size": 48, "color": "accent" }
{ "type": "button", "icon": "assets/siguiente.png", "do": "media.next" }
```

- `do` (obligatorio): qué hace, de una lista cerrada. `media.toggle` (pausa o
  seguir), `media.next` (siguiente) y `media.previous` (anterior). Un botón no
  puede abrir programas ni direcciones.
- El widget tiene que declarar una fuente `media` en `data` (§4), aunque no
  enseñe sus campos. La orden va a la app que suena en ese momento.
- `icon` (obligatorio): un PNG de `assets/`, con las mismas reglas que el
  `src` de `image`. Con `{{musica.playing}}` cambia entre pausa y seguir.
- `size` (opcional): el diámetro, de 24 a 96 px lógicos; 36 si falta. El icono
  ocupa la mitad.
- `color` (opcional): tiñe el icono, como en `image`.
- En reposo solo se ve el icono; al pasar el ratón aparece un círculo claro.
  Si la app que suena no admite esa orden (o no suena nada), el icono se ve
  tenue y no se puede pulsar.
- Un clic pulsa; si el ratón se mueve unos píxeles sin soltar, se arrastra el
  widget (salvo con «Bloquear posición»). El clic derecho abre el menú.
- Dentro de un `row`, se centra en vertical, como un anillo.

### `sparkline`

Desde Harusaka 0.11.0 (un añadido al formato 1, §8: un motor anterior
avisa de que el componente es desconocido y pide actualizar Harusaka).

```json
{ "type": "sparkline", "value": "{{sys.cpu}}" }
{ "type": "sparkline", "value": "{{sys.net_down}}", "points": 60, "h": 48, "color": "good" }
```

- `value` (obligatorio): exactamente `"{{fuente.campo}}"`, con una fuente
  `system` (§4). Cada lectura de la fuente añade un punto, aunque el valor
  no cambie: con `every: 2s` y 30 puntos, la gráfica enseña el último minuto.
- `points` (opcional, 10–120, 30 si falta): cuántos valores guarda. El más
  nuevo va en el borde derecho; al arrancar, la línea empieza a la derecha y
  va llenando el ancho.
- `h` (opcional, 16–128 px lógicos, 32 si falta): el alto.
- Escala: un campo porcentual (§4) va de 0 a 100; los demás (`net_down`,
  `mem_mb`…), de 0 al mayor valor que se ve en ese momento.
- Se dibuja la línea y, debajo, el área rellena del mismo color, más tenue.
  Color de Harusaka, o el de `color` (§3), que con condiciones mira el último
  valor. Una lectura sin dato corta la línea.
- Ocupa todo el ancho, como `bar`: no puede ir dentro de `row` ni de `grid`.
- Los valores se guardan en memoria, no en disco: al recargar o reiniciar
  Harusaka, la gráfica empieza de nuevo.

### `grid` y `calendar`

Desde Harusaka 0.11.0 (añadidos al formato 1, §8: un motor anterior avisa
de que el componente es desconocido y pide actualizar Harusaka).

```json
{ "type": "grid", "columns": 3, "children": [
  { "type": "ring", "value": "{{sys.cpu}}" },
  { "type": "ring", "value": "{{sys.mem}}" },
  { "type": "ring", "value": "{{sys.disk_free}}" },
  { "type": "text", "value": "CPU", "style": "caption" },
  { "type": "text", "value": "Memoria", "style": "caption" },
  { "type": "text", "value": "Disco", "style": "caption" }
]}
{ "type": "calendar", "source": "hoy" }
```

- `grid` reparte el ancho útil en `columns` (1–12) columnas iguales y coloca
  los hijos de izquierda a derecha y de arriba abajo. Cada hijo se centra en
  su celda; cada fila mide lo que su hijo más alto, con 8 px entre filas.
  Como `bar`, ocupa todo el ancho: no puede ir dentro de `row` ni de otro
  `grid`, y dentro de una celda no caben `bar`, `grid` ni `calendar`. Un
  texto más ancho que su celda acaba en «…» si va directo o dentro de un
  `column`; dentro de un `row` no se recorta: elige textos cortos o menos
  columnas. (Antes de Harusaka 0.16.0 no se recortaba en ningún caso.)
- `align` de `grid` (opcional, desde Harusaka 0.16.0): `"center"` (por
  defecto) o `"start"`, que pone cada hijo a la izquierda de su celda. Un motor
  anterior lo ignora y los centra.
- `calendar` dibuja el mes de la fecha de una fuente `time` (`source`,
  obligatorio; con su zona, si la tiene, §4): una fila con los días de la
  semana y debajo las semanas, en 7 columnas de todo el ancho y filas de
  24 px. El primer día de la semana y los nombres de los días son los del
  formato regional de Windows. Hoy va sobre un círculo del color de Harusaka,
  o del de su `color` (§3). Ocupa 4, 5 o 6 semanas según el mes: deja alto
  para 6 (7 filas, 168 px). Cambia solo al cambiar el día, así que un
  `every` de `1m` basta. El mes y el año, como título, van en un `text` con
  `{{hoy.month_name}}` y `{{hoy.year}}`.

### `free`: cada pieza en su sitio

Desde Harusaka 0.17.0 (un añadido al formato 1, §8: un motor anterior avisa
de que el componente es desconocido y pide actualizar Harusaka).

```json
"ui": {
  "type": "free",
  "children": [
    { "type": "image", "src": "assets/fondo.png", "w": 240, "h": 120, "x": 0, "y": 0 },
    { "type": "text", "value": "{{now.hh}}:{{now.mm}}", "style": "display", "x": "center", "y": 20 },
    { "type": "bar", "value": "{{sys.cpu}}", "x": 16, "y": "end", "w": 100 }
  ]
}
```

- Solo puede ser el primer componente de `ui`. Sus hijos no se ordenan: cada
  uno va donde dice, y se pueden pisar.
- `x` e `y` (opcionales, en cada hijo): `"start"` (por defecto), `"center"` o
  `"end"`, dentro del margen del widget; o un número de 0 a 1600, los px
  lógicos desde el borde izquierdo o el de arriba. Con `"center"` y `"end"`, un
  texto sigue en su sitio aunque cambie de largo.
- `w` (opcional, de 16 a 1600): el ancho del hijo; en `image`, el suyo de
  siempre. Lo que ocupa todo el ancho (`bar`, `divider`, `sparkline`,
  `calendar`, `note`, `grid`) llega, sin él, hasta el borde derecho.
- Las imágenes se dibujan siempre debajo de los textos y las formas.

### `divider`

Desde Harusaka 0.16.0 (un añadido al formato 1, §8: un motor anterior avisa
de que el componente es desconocido y pide actualizar Harusaka).

```json
{ "type": "divider" }
```

Una línea fina y tenue para separar partes de un widget. Ocupa todo el ancho,
como `bar`: no puede ir dentro de `row` ni de `grid`. No tiene opciones.

### `note`

Desde Harusaka 0.14.0 (un añadido al formato 1, §8). Texto que escribe el
usuario, guardado solo en su equipo. Ejemplo completo: `examples/notes`.

```json
"action": { "hotkey": "Alt+N" },
"ui": {
  "type": "column",
  "children": [
    { "type": "text", "value": "Nota", "style": "caption", "color": "accent" },
    { "type": "note", "h": 166, "placeholder": "Haz clic para escribir" }
  ]
}
```

- `h` (obligatorio, 40–1200): alto en píxeles lógicos. Ocupa todo el ancho,
  así que no puede ir dentro de `row`. Uno por widget como mucho.
- `placeholder` (opcional, hasta 120 caracteres): lo que se ve en una nota
  vacía, atenuado.
- Se dibuja con el estilo `body`; si tiene varias líneas, la primera va en
  seminegrita, como título. Lo que no cabe se recorre con la rueda del ratón
  (antes de Harusaka 0.18.0 se cortaba con «…») y se lee también al abrirla. No admite `color`.
- **Un clic** la abre en una ventana para escribir, encima del widget. Se
  guarda sola (poco después de dejar de escribir y al cerrar), y se cierra con
  Esc o al hacer clic fuera. Ctrl+Tab pasa a la nota siguiente. Hasta 10.000
  caracteres, sin formato.
- `action` es opcional: su `hotkey` (§3.1) abre la última nota que se
  escribió, en el centro de la pantalla, y al repetirlo la cierra. `web` no
  vale aquí.
- **Cada copia es una nota distinta.** Se guardan como texto normal (UTF-8) en
  la carpeta de widgets, junto a `escritorio.json`: `nota-1.txt`,
  `nota-2.txt`… Quitar una copia con texto pregunta antes y borra su archivo.
  Al quitar el widget entero, los archivos se quedan: si se vuelve a instalar,
  sus copias los recuperan.
- El widget **no puede leer** lo escrito: no hay ninguna plantilla ni fuente
  que lo dé, así que no puede acabar en una `url` de `http-json`.

### `size`: tamaño de letra

Desde Harusaka 0.17.0 (un añadido al formato 1, §8: un motor anterior no hace
caso de la clave y usa el tamaño del estilo).

```json
{ "type": "text", "value": "{{now.hh}}:{{now.mm}}", "style": "display", "size": 72 }
```

- `size` (opcional, en `text`): el tamaño de la letra, de 8 a 200 px lógicos.
  El estilo sigue dando la fuente, el grosor y el color.

### `font`: fuente

Desde Harusaka 0.17.0 (otro añadido: un motor anterior usa la fuente del
estilo).

```json
{ "type": "text", "value": "{{now.hh}}:{{now.mm}}", "style": "display", "font": "palatino" }
```

- `font` (opcional, en `text`): `bahnschrift`, `palatino` (Palatino Linotype),
  `consolas`, `ink-free`, `segoe-script`, `impact` o `comic-sans`. Otro nombre
  es un error de carga.
- Todas vienen con Windows 11. No metas archivos de fuentes en `assets/`:
  Harusaka no los usa, y la licencia de las de Windows no deja distribuirlos.
- El grosor lo sigue dando el estilo; `impact` e `ink-free` tienen uno solo.

### `color`: colores con nombre y condiciones

Desde Harusaka 0.11.0 (un añadido al formato 1, §8; un motor anterior lo
ignora y dibuja el widget con sus colores de siempre). Vale en `text`, `bar`,
`ring`, `sparkline`, `image`, `button` y `calendar`.

```json
{ "type": "text", "value": "Sin conexión", "color": "muted" }
{ "type": "bar", "value": "{{sys.cpu}}",
  "color": { "when": [ { "above": 90, "color": "bad" },
                       { "above": 70, "color": "warn" } ] } }
{ "type": "text", "value": "{{wx.temp}}°",
  "color": { "from": "{{wx.temp}}", "default": "good",
             "when": [ { "below": 0, "color": "accent" } ] } }
```

- El color es un **nombre**, no un código (también vale en `image`, para
  teñirla): el autor dice qué significa y el
  tema pone el tono (§5), para que todos los widgets combinen. `accent` (el
  color de Harusaka que elige el usuario), `good`, `warn`, `bad` y `muted`.
  Un nombre desconocido es un error de carga.
- Sin `color`, lo de siempre: el color del estilo en los textos y `accent` en
  barras y anillos. En un anillo, `color` pinta el arco; `label` sigue con su
  estilo.
- **Con condiciones**, un objeto:
  - `from`: el campo que se mira, exactamente `"{{fuente.campo}}"` (no un
    ajuste). Obligatorio en `text`; en `bar` y `ring`, si falta, su `value`.
    Puede ser cualquier campo: se usa su valor numérico, o su texto leído
    como número.
  - `when`: de 1 a 8 reglas, cada una con `above` («si pasa de», estrictamente
    mayor) o `below` («si baja de», estrictamente menor), un número, y su
    `color`. Se miran en orden y **gana la primera que se cumple**: escribe
    antes la más extrema (`above: 90` antes que `above: 70`).
  - `default` (opcional): el color cuando no se cumple ninguna, o cuando el
    campo no tiene dato o no es un número. Si falta, el de siempre.
- Solo se repinta lo que cambia de color, cuando cambia el campo que mira.

### 3.1 Widgets de acción: `action`, `input` y `list`

(Un widget con `note` y `action` no es un widget de acción: ver `note` en §3.)

Un widget con `action` no se coloca en el escritorio: no existe hasta que el
usuario pulsa su atajo. Entonces aparece encima de todo, centrado en el
monitor del ratón, con el teclado en su `input`. Se cierra con Esc, al hacer
clic fuera o al volver a pulsar el atajo, y al cerrarse se libera entero.

```json
"action": {
  "hotkey": "Alt+Space",
  "web": "https://www.google.com/search?q={query}"
},
"data": { "apps": { "provider": "apps" } },
"ui": {
  "type": "column",
  "children": [
    { "type": "input", "placeholder": "Buscar apps o en la web" },
    { "type": "list", "items": "apps", "max": 7 }
  ]
}
```

- `hotkey` (obligatorio): modificadores (`Ctrl`, `Alt`, `Shift`, `Win`) y una
  tecla (`Space`, `A`–`Z`, `0`–`9`, `F1`–`F24`) unidos con `+`. Hace falta
  `Ctrl`, `Alt` o `Win`: una tecla sola, o solo con `Shift`, se quitaría a
  todas las aplicaciones. Si otra aplicación ya usa el atajo, se avisa al
  cargar y el widget queda sin atajo. Es el atajo por defecto: el usuario
  puede elegir otro en Harusaka Studio (Ajustes), que se guarda en
  `escritorio.json` (`atajos`) sin tocar el widget. Mientras la ventana
  activa ocupa su monitor entero (un juego, un vídeo o una presentación a
  pantalla completa), Harusaka suelta los atajos: las teclas llegan a esa
  aplicación y el widget no se abre.
- `web` (opcional): URL `https://` con un único `{query}`, que se sustituye
  por la búsqueda codificada. Si está, la última fila de `list` es «Buscar
  «…» en la web». El widget no hace peticiones: se abre el navegador.
- `input`: el campo de texto. `placeholder` (opcional, hasta 120
  caracteres) se ve con el campo vacío. Se dibuja con el estilo `title`.
  Teclas: ←/→ (con Ctrl, por palabras), Inicio, Fin, Retroceso y Supr (con
  Ctrl, la palabra entera) y Ctrl+V para pegar (los saltos de línea quedan
  en un espacio). Con Shift, las flechas, Inicio y Fin seleccionan; Ctrl+A
  selecciona todo, Ctrl+C copia y Ctrl+X corta. Escribir, pegar o borrar
  con texto seleccionado lo sustituye. Un clic en el texto coloca el
  cursor; arrastrar o Shift+clic seleccionan.
- `list`: los resultados de la fuente `items`, que debe ser de `apps`. `max`
  (1–20, por defecto 20) limita las filas; también las limita el alto del
  widget. ↑/↓ eligen, Enter o un clic abren la fila elegida. Cada
  aplicación lleva su icono; la primera vez, mientras se crea la caché de
  iconos, salen sin él y aparecen en cuanto está lista (unos segundos), sin
  cerrar el buscador.
- El usuario elige en Harusaka Studio (Ajustes) cómo se ven las aplicaciones
  de `list`, y se guarda en `escritorio.json` (`buscador`) sin tocar el
  widget: en lista (por defecto), en cuadrícula con iconos grandes, o las
  recientes en cuadrícula y los resultados en lista. La cuadrícula enseña dos
  filas como mucho, sin contar `max`; en un widget donde no cabe (menos de
  unos 220 × 270) se ve la lista. En ella, ←/→ también eligen, con el cursor
  al final del texto.
- `size.h` es el alto máximo: la ventana crece y encoge con las filas que
  hay. Con el campo vacío y sin recientes, solo se ve el campo.
- Con el campo vacío, `list` enseña las últimas aplicaciones abiertas desde
  el buscador (recientes), y al buscar, una reciente gana los empates. Se
  guardan solo en el equipo, en `%APPDATA%\Harusaka\recientes.txt` (hasta
  20); las búsquedas web no se guardan. Supr, con el campo vacío, quita de
  recientes la fila elegida, que lo indica a la derecha («Supr: quitar»).
- `input`, `list` y el proveedor `apps` solo valen en widgets de acción.
- En el formato 1, la `ui` de un widget de acción es siempre una `column` con un
  `input` y, opcionalmente, un `list` debajo, y su única fuente puede ser
  `apps`. El fondo es un tinte oscuro casi opaco: delante de otras ventanas,
  el fondo de escritorio desenfocado no correspondería con lo que hay detrás.

## 4. Proveedores de datos

Cada entrada de `data` declara una fuente: `{ "provider": …, "every": … }`.
`every` es un intervalo con unidad: `"30s"`, `"5m"`, `"1h"`. Es opcional: sin él, la
fuente usa el intervalo mínimo de su proveedor (en la tabla).

Una fuente **solo se arranca si algún componente la usa**. Las actualizaciones
se alinean al reloj (con `"1s"`, en cada cambio de segundo; con `"1m"`, en cada
cambio de minuto) y un único planificador del motor despierta al proceso solo
cuando vence alguna.

| Proveedor   | Campos                                                                      | Intervalo mínimo |
|-------------|-----------------------------------------------------------------------------|------------------|
| `time`      | `hh` (00–23), `mm`, `ss`, `date_long` (fecha larga en el idioma de Harusaka, con el formato regional de Windows si es del mismo idioma). Desde Harusaka 0.11.0: `day` (1–31), `month` (1–12), `year`, `month_name` y `weekday` (nombres del mes y del día, en el idioma de Harusaka y con mayúscula inicial). Desde Harusaka 0.16.0: `diff`, con una zona, lo que va por delante o por detrás de la hora del equipo (`+8 h`, `−3:30 h`, `+10 h · mañana`, `misma hora`); sin zona, vacío. | 1 s |
| `system`    | `cpu`\* (CPU total, %), `mem`\* (memoria física usada, %), `mem_mb` (memoria usada, MB), `disk_free`\* (espacio libre en C:, %). Desde Harusaka 0.11.0: `battery`\* (carga de la batería, %), `battery_min` (minutos que le quedan), `plugged` (1 si está enchufado, 0 si no), `charging` (1 si está cargando, 0 si no), `net_down` y `net_up` (velocidad de bajada y de subida, KB/s). | 1 s |
| `http-json` | Los que declara la fuente en `fields`: rutas dentro del JSON que devuelve una URL `https://`. Requiere permiso (§6). Ver §4.1. | 5 min |
| `media`     | Desde Harusaka 0.11.0: la música que suena (la sesión que enseña el panel de volumen de Windows: Spotify, el navegador, el reproductor…): `title`, `artist`, `album`, `playing` (1 si está sonando, 0 si no) y `active` (1 si alguna app tiene una sesión, aunque esté en pausa). | por evento |
| `apps`      | Lista: las aplicaciones del menú Inicio (de escritorio y de la Store), para `list`. Se buscan sin distinguir mayúsculas ni tildes: primero las que empiezan por la búsqueda, después las que tienen una palabra que empieza por ella, después el resto. Solo en widgets de acción. | por evento (al abrir) |

\* Campo porcentual (0–100): puede alimentar `bar` y `ring`. Como texto, todos
los campos de `system` son enteros sin decimales.

Batería y red, en detalle:

- En un equipo sin batería (de sobremesa), `battery` y `battery_min` no tienen
  dato (se ven como `–`), `plugged` es 1 y `charging` es 0. `battery_min`
  tampoco tiene dato mientras Windows no lo calcula (p. ej. enchufado).
- `plugged` y `charging` valen 1 o 0 para usarlos en condiciones de `color`
  (§3) o en la ruta de una imagen: `"assets/bateria-{{sys.charging}}.png"`.
- `net_down` y `net_up` suman las interfaces físicas conectadas (Wi-Fi,
  Ethernet); las virtuales (VPN, Hyper-V) no, porque su tráfico ya pasa por
  una física. Son la media desde la lectura anterior, así que con `every`
  más largo, más suave. La primera lectura no tiene dato.
- El motor solo lee la batería y la red si algún widget usa esos campos.

Música (`media`), en detalle:

- Va por eventos: Windows avisa cuando cambia la canción, el estado o la
  app, y solo entonces se relee. `every` no cuenta; todas las fuentes
  `media` comparten un solo proveedor.
- Sin nada sonando, los textos quedan vacíos y `playing` y `active` valen 0.
  Una app en pausa sigue dando su canción, con `playing` a 0.
- Los textos los escribe la otra app: llegan sin caracteres de control y
  con 200 caracteres como mucho. Un texto más ancho que el widget se recorta
  con «…».
- `playing` y `active` sirven para condiciones de `color` (§3) o para la
  ruta de una imagen: `"assets/{{musica.playing}}.png"`.
- Los campos son de solo lectura. Para pausar o cambiar de canción, el
  componente `button` (§3).

Los proveedores se **comparten entre widgets**: todas las fuentes `time` con el
mismo `every` leen un único proveedor, y todas las fuentes `system` leen una
única instancia, que se actualiza al `every` más corto que pida cualquiera de
ellas. Sus lecturas se alinean al segundo del reloj, como las de `time`, para
que el motor despierte una sola vez por segundo aunque haya varios widgets.

Una fuente `time` puede llevar `"zone": "<ajuste>"`, el nombre de un ajuste
de tipo `zone` (§4.2): da la hora de la zona que tenga cada copia. Las copias
con la misma zona (y el mismo `every`) comparten proveedor.

```json
"settings": { "zone": { "type": "zone", "label": "Zona horaria", "default": "local" } },
"data": { "now": { "provider": "time", "every": "1s", "zone": "zone" } }
```

No hay scripts en el formato 1: las transformaciones que haga falta (formatos de número,
unidades) se ofrecerán como campos del proveedor o filtros declarativos, nunca
como código del widget.

### 4.1 `http-json`

```json
"permissions": { "network": ["api.open-meteo.com"] },
"data": {
  "wx": {
    "provider": "http-json",
    "url": "https://api.open-meteo.com/v1/forecast?latitude=40.42&longitude=-3.70&current=temperature_2m,weather_code",
    "every": "15m",
    "fields": {
      "temp": { "path": "current.temperature_2m", "decimals": 0 },
      "code": "current.weather_code",
      "sky":  { "path": "current.weather_code", "map": { "0": "Despejado", "3": "Nublado" } }
    }
  }
}
```

- `url`: `https://`, hasta 2048 caracteres, sin espacios, puerto, usuario ni
  fragmento (`#`). Su dominio tiene que estar en `permissions.network`; si no,
  es un error de carga. Puede llevar ajustes de la copia,
  `{{settings.city.lat}}` (§4.2), pero solo después del dominio: un ajuste
  nunca cambia a qué sitio se conecta el widget. Sus valores van codificados
  para URL.
- `fields`: de 1 a 32 campos. Cada uno es una ruta (texto) o un objeto:
  - `path`: claves separadas por puntos; en una lista, el índice
    (`daily.temperature_2m_max.0`). Hasta 16 partes.
  - `decimals` (0–6): redondea un número.
  - `percent` (`true`): el campo es un porcentaje y puede alimentar `bar` y
    `ring` (se recorta a 0–100).
  - `map`: sustituye el texto resultante (hasta 64 entradas de 64
    caracteres). Lo que no está en `map` se queda como está.
- Se usan como los demás: `{{wx.temp}}°`.
- Un campo sin dato (aún no hay respuesta, la ruta no existe o apunta a una
  lista o un objeto) se ve como `—`.
- Cada widget puede tener hasta 4 fuentes `http-json`. Las fuentes iguales
  (misma URL y mismos campos, p. ej. las copias de un widget) comparten una
  única petición.

Cómo lo hace el motor: la petición la hace un proceso hijo de corta vida, no
el residente (ver el anexo). El último dato se guarda en disco: al arrancar,
el widget lo muestra enseguida, y solo vuelve a pedirse cuando ese dato tiene
ya la antigüedad de `every`. Si una petición falla (sin conexión, respuesta
distinta de 200, JSON no válido, más de 256 KB), no se borra nada: el widget
sigue con el último dato y se reintenta al cabo de `every`. Al cargar los
widgets se borran los datos guardados que ya no usa ninguna copia (p. ej. los
de una ciudad que se cambió por otra).

### 4.2 Ajustes de cada copia: `settings`

Un widget puede declarar qué se puede ajustar en cada copia (la ciudad del
clima, las unidades…). Cada copia guarda sus valores; dos copias del mismo
widget pueden mostrar ciudades distintas.

```json
"settings": {
  "city": {
    "type": "place", "label": "Ciudad",
    "default": { "name": "Madrid", "lat": 40.4168, "lon": -3.7038 }
  },
  "units": {
    "type": "choice", "label": "Unidades", "default": "metric",
    "options": {
      "metric":   { "label": "°C · km/h", "temp": "celsius",    "wind_label": "km/h" },
      "imperial": { "label": "°F · mph",  "temp": "fahrenheit", "wind_label": "mph" }
    }
  }
}
```

- Se usan como `{{settings.<ajuste>.<campo>}}`, en los textos y en la `url` de
  `http-json` (§4.1): `{{settings.city.name}}`, `{{settings.units.temp}}`.
- Tipos:
  - `place`: un lugar. Campos `name` (hasta 64 caracteres), `lat` (−90 a 90)
    y `lon` (−180 a 180), escritos con 4 decimales. Se elige en el menú
    del widget («Ciudad: Madrid…»), buscándola por su nombre en el buscador
    de ciudades de Open-Meteo, o en Studio.
  - `choice`: una opción de una lista fija (hasta 16). Cada opción tiene
    `label` y los mismos campos de texto (hasta 8, de hasta 64 caracteres);
    sus campos son `label` y esos. Se elige en el menú del widget (clic
    derecho) o en Studio.
  - `zone`: una zona horaria, para la fuente `time` (§4). `default` es
    `"local"` (la hora del equipo) o, desde Harusaka 0.16.0, una zona:
    `{ "id": "Tokyo Standard Time", "name": "Tokio" }`. Campos `name` (lo que se
    enseña: «Lima», o «Hora local» con la del equipo) e `id` (la clave de
    Windows, p. ej. `SA Pacific Standard Time`). Se elige en Studio,
    buscando por ciudad o por desfase («UTC+01»); el menú del widget
    («Zona horaria: Lima…») abre Studio en esa copia. El horario de verano
    lo aplica Windows.
- `label` y `default` son obligatorios. Hasta 8 ajustes por widget. Los
  nombres de ajustes, de opciones y de campos llevan solo letras ASCII,
  cifras y `_`. `settings` no puede ser el nombre de una fuente de `data`.
- Los valores de cada copia se guardan en `escritorio.json` (en la carpeta de
  widgets). Un valor guardado que no encaja con la declaración (otra opción,
  coordenadas fuera de rango…) se cambia por el de por defecto.
- Los widgets de acción no admiten `settings` en el formato 1.

## 5. Estilos y tema

El texto lleva un **estilo por nombre** (y, si hace falta, `size` y `font`, §3), y el
**tema global** del motor decide su aspecto. Así todos los widgets casan entre
sí y con Windows, y el usuario puede cambiar el tema de una vez.

| Estilo    | Uso                     | Tema por defecto |
|-----------|-------------------------|------------------|
| `display` | Cifra o dato principal  | Segoe UI Variable Display, seminegrita, 48 |
| `title`   | Títulos                 | Segoe UI Variable Display, seminegrita, 20 |
| `body`    | Texto normal            | Segoe UI Variable Text, normal, 14 |
| `caption` | Texto secundario        | Segoe UI Variable Text, normal, 14, atenuado |

Los colores de `color` (§3) también los pone el tema:

| Color    | Significa               | Panel oscuro (por defecto) | Panel claro |
|----------|-------------------------|------------------|------------------|
| `accent` | Lo destacado            | El color de Harusaka del usuario (por defecto Sakura, `#E0709A`) | El mismo, oscurecido hasta que se lea sobre blanco |
| `good`   | Bien, en orden          | `#4FC9A4` | `#14795A` |
| `warn`   | Atención                | `#E9B44C` | `#8F5B00` |
| `bad`    | Mal, urgente            | `#F2665E` | `#BF3029` |
| `muted`  | Secundario, apagado     | El de `caption` | El de `caption` |

El **tono** del panel, oscuro o claro, lo elige el usuario en cada copia (menú
del widget > «Fondo», o Harusaka Studio). El widget no tiene que hacer nada: el
texto pasa a oscuro. Un PNG blanco con transparencia (un icono) se ve también en
oscuro; las demás imágenes, tal cual.

En vez del cristal, el usuario puede elegir un **color liso** (en Studio). El
texto se pone oscuro o claro, el que mejor se lea sobre ese color, y los colores
con nombre se acercan al del texto lo justo para distinguirse. También puede
elegir un **degradado** fijo de dos colores: si el mismo texto no se leería en
todo él, uno de los colores se pinta más parecido al otro.

Sin `style`, un `text` usa `body`.

## 6. Permisos

Todo está bloqueado salvo lo que el widget declara y el usuario acepta al
instalarlo:

```json
"permissions": { "network": ["api.example.com", "*.example.org"] }
```

- `network`: dominios a los que puede ir `http-json`. Solo HTTPS.
  Una URL fuera de la lista falla aunque esté escrita en el widget.
  - `api.example.com` vale solo para ese dominio exacto.
  - `*.example.org` vale para cualquier subdominio (`a.example.org`,
    `a.b.example.org`), no para `example.org`. Detrás de `*.` tiene que haber
    al menos dos partes: `*` y `*.com` no son válidos.
  - Hasta 16 dominios, sin puerto, usuario ni direcciones IP entre corchetes.
  - No se siguen redirecciones (podrían llevar a otro dominio) ni se guardan
    cookies.
  - Al instalar, la confirmación enumera estos dominios.
- No hay acceso a archivos locales, al portapapeles ni a otros procesos.

## 7. Límites que impone el motor

El motor protege su presupuesto de memoria y CPU frente a cualquier widget.
Superar un límite es un error de carga (o, en ejecución, el dato se descarta):

| Límite                              | Valor |
|-------------------------------------|----------|
| Tamaño de `widget.json`             | 256 KB |
| `name`, `author`, `license`         | 64 caracteres |
| `description`                       | 280 caracteres |
| `homepage`                          | `https://`, 512 caracteres |
| Nombres de fuentes, campos y ajustes | letras ASCII, cifras y `_`; 32 caracteres |
| Nodos en el árbol `ui`              | 256 |
| Profundidad del árbol `ui`          | 16 niveles (el JSON en sí, 128: límite de `serde_json`) |
| `size.w`, `size.h`                  | 40–1600 px lógicos |
| Intervalo mínimo de cada proveedor  | ver §4 |
| `value` de `bar` y `ring`           | 0–100 |
| `color.when`                        | 1–8 reglas; umbrales de ±1.000.000.000 |
| `image`                             | caja `w`, `h` de 8–256 px lógicos; PNG de hasta 1 MB y 512 × 512 px; animado, 256 × 256 px y 120 fotogramas |
| `size` de `button`                  | 24–96 px lógicos |
| `columns` de `grid`                 | 1–12 |
| `note`                              | una por widget; `h` 40–1200 px lógicos; `placeholder` de 120 caracteres; 10.000 caracteres escritos |
| `sparkline`                         | `points` 10–120; `h` 16–128 px lógicos |
| Widgets cargados a la vez           | 32 (los siguientes se avisan y no se cargan) |
| Copias en el escritorio (ventanas)  | 32 en total; «Añadir otra copia» se desactiva al llegar |
| Filas de `list` (`max`)             | 1–20 |
| `action.web`                        | `https://`, hasta 512 caracteres, un único `{query}` |
| `placeholder` de `input`            | 120 caracteres |
| Búsqueda escrita en `input`         | 256 caracteres |
| Aplicaciones que lee `apps`         | 4000 |
| Peso total de `assets/`             | 2 MB; no se admiten enlaces simbólicos |
| Paquete `.hwidget` en disco          | 4 MB |
| `translations`                      | 32 idiomas de 200 textos |
| Entradas del zip                    | 256 |
| `preview.png`                       | 1 MB |
| Respuesta de `http-json`            | 256 KB, tal como llega (sin compresión) |
| Fuentes `http-json` por widget      | 4 |
| `url` de `http-json`                | `https://`, 2048 caracteres |
| Campos de una fuente `http-json`    | 32; rutas de hasta 16 partes; `map` de 64 entradas |
| Valor de un campo `http-json`       | 256 caracteres (se corta) |
| Dominios en `permissions.network`   | 16 |
| `settings`                          | 8 ajustes; 16 opciones por `choice`, con hasta 8 campos; textos de 64 caracteres |

## 8. Versionado y compatibilidad

`"format"` marca la versión del formato. La promesa del formato 1:

- **Un widget del formato 1 sigue funcionando** en todas las versiones
  futuras de Harusaka, que leerán el formato 1 aunque salgan otros.
- **Dentro del formato 1 solo se añade**:
  - claves opcionales nuevas (con un valor por defecto que se comporta como
    hoy);
  - componentes, estilos, proveedores, campos y tipos de ajuste nuevos;
  - límites más amplios.

  Nunca se quita nada, ni cambia lo que ya significa algo, ni se estrecha un
  límite.
- Un widget que usa algo añadido después (p. ej. un componente nuevo) no se
  carga en un Harusaka anterior, y el aviso dice que hay que actualizar
  Harusaka. Una clave opcional nueva, en cambio, se ignora: el widget se ve
  como sin ella.
- Un cambio que rompa algo solo puede llegar con `"format": 2`, y Harusaka
  seguirá leyendo el formato 1.
- El `0` fue el borrador anterior al 1 (hasta Harusaka 0.2.0). Se lee con las
  reglas del formato 1.

## 9. Previsto

No es parte del formato 1. Puede llegar en una versión posterior, como
añadido (§8), y cambiar antes de llegar:

- Componentes: `image` de una URL permitida (la de `assets/` ya está, §3), `spacer`,
  `sparkline` de otras fuentes (la de `system` ya está, §3) y `heatmap`
  (cuadrícula de intensidades).
- Superficies: `solid` (panel opaco) y `none` (sin panel).
- Ajustes en los widgets de acción, y otros widgets de acción.
- Más acciones para `button`.
- Más idiomas de Harusaka, además del inglés y el español.

---

## Anexo: cómo lo hace el motor

Este anexo no es parte del formato: explica cómo cumple el motor actual lo
que el formato pide, y puede cambiar sin que cambie ningún widget.

Sobre `http-json`: HTTPS carga en el proceso la pila TLS de Windows, que no
se descarga después, y una petición puede tardar. Por eso la hace un proceso
hijo de corta vida, `harusaka.exe --fetch <carpeta del widget> <fuente>
<ajustes>`, con WinHTTP del sistema (sin dependencias nuevas). El hijo no es
un descargador genérico: vuelve a leer y validar el `widget.json` de esa
carpeta, valida los ajustes de la copia (un JSON) contra su declaración como
hace el residente, pide solo la URL que declara esa fuente, con esos ajustes
y si su dominio tiene permiso, y vuelve a comprobar el dominio tras analizar
la URL con WinHTTP. Las copias con los mismos ajustes comparten petición y
caché. Solo HTTPS
al puerto 443, TLS 1.2 o 1.3, sin redirecciones ni cookies, con tiempos
máximos (10 s para resolver, conectar y enviar, y 15 s para recibir). Saca de
la respuesta solo los campos declarados, ya como texto, los guarda en
`%LOCALAPPDATA%\Harusaka\red\<clave>.txt` y avisa al residente, que lee ese
archivo pequeño: el residente no analiza respuestas de la red ni carga TLS.
La clave depende de la URL y de los campos, así que si el widget cambia no se
reutilizan datos que ya no le corresponden.

Sobre `place`: el lugar se busca en un proceso hijo de corta vida,
`harusaka.exe --pick-place`, con su propia ventana (controles de Windows) y
WinHTTP. Solo se conecta a `geocoding-api.open-meteo.com`, que no hace falta
declarar en `permissions.network`: lo usa el motor, no el widget, y solo
cuando el usuario escribe. El lugar elegido llega al residente con
`WM_COPYDATA`; el residente comprueba que la copia sigue siendo de ese widget
y que el lugar encaja con el ajuste antes de guardarlo.

Sobre `apps`: leer `shell:AppsFolder` y abrir una aplicación carga en el
proceso el Shell y el repositorio de aplicaciones de la Store, que Windows no
descarga después. En el residente dejaban ~1,8 MB de más tras el primer uso.
Por eso lo hace un proceso hijo de corta vida, que se lleva esa memoria al
salir: `harusaka.exe --list-apps` escribe `nombre\tdestino` por línea;
`--list-apps` también pone al día, después de entregar la lista y con
prioridad de segundo plano, una caché de iconos en
`%LOCALAPPDATA%\Harusaka\iconos-<px>.bin` por cada tamaño que usa el estilo
elegido. El residente lee de ella solo los
iconos de las filas que se ven y los compone a mano en la DIB, sin bitmaps de
Direct2D. La primera vez, mientras se crea la caché, las filas salen sin
icono. `--open-app` abre una aplicación solo si su identificador está, igual y
entero, en `shell:AppsFolder`; `--open-web` abre solo URL `https://` sin
espacios ni caracteres de control. Los hijos no pasan por la detección de
instancia única.

Sobre `glass`: con una ventana con capas (`UpdateLayeredWindow`) Windows no
aplica el desenfoque Acrylic/Mica del sistema. Por eso el motor dibuja él
mismo el fondo de escritorio del monitor principal, reducido y desenfocado,
detrás del tinte oscuro. Solo con los modos de ajuste Rellenar y Estirar; con
otro modo, sin imagen o ante un error, el panel es translúcido sin
desenfoque, como antes.

Con un fondo animado (Wallpaper Engine, Lively…), la imagen de Windows no es
lo que se ve: el vídeo o la escena se dibuja en una ventana de otro proceso
metida detrás de los iconos (`Progman` → `WorkerW` → su ventana, en Windows 11
24H2). El motor lo detecta y, en vez de leer la imagen, copia la pantalla
reducida al mismo mapa, con sus propias ventanas marcadas con
`WDA_EXCLUDEFROMCAPTURE` (Windows las quita de la copia, no de la pantalla).
Solo copia si ninguna otra ventana tapa los widgets con el margen del
desenfoque; las superposiciones transparentes (que dejan pasar el ratón, o
«siempre encima» a pantalla completa sin ser la ventana activa) no cuentan.
Copia al mostrarse el escritorio (y otra vez a los 3 y 5,5 s, por si el fondo
aún cargaba) y, mientras el escritorio está a la vista, una vez por minuto.
La última copia, ya reducida y desenfocada (unos 130 KB), se guarda en
`%LOCALAPPDATA%\Harusaka\captura-glass.bin` (la primera de cada sesión y,
después, como mucho una vez cada 10 minutos), y al arrancar se usa hasta que
se pueda copiar de nuevo, si es del mismo monitor y la misma escala. Sin
ella, hasta la primera copia el panel es liso. En el blur se ven también los
iconos del escritorio, desenfocados, como en el Acrylic de Windows.

### Lectura del JSON

`widget.json` viene de terceros, así que lo analiza `serde_json` (biblioteca
probada y muy usada) a un `serde_json::Value`, y no un lector propio. El orden
de comprobación es:

1. Tamaño del manifiesto (≤ 256 KB), antes de leerlo y antes de analizarlo.
2. Sintaxis JSON con `serde_json` (que además corta el anidamiento a 128).
3. Límites del formato: versión, tamaño, intervalos, número de nodos,
   profundidad de `ui` y peso de `assets/`.

Coste: unos 24 KB de binario. En memoria no hay diferencia apreciable,
porque el JSON se analiza una vez al cargar y el árbol de valores se libera
en cuanto se construye el widget.

### Lectura del paquete

El zip lo lee el crate `zip` (solo deflate, con `miniz_oxide`, en Rust puro),
no un lector propio. Encima van las reglas de §1: una lista blanca de rutas y
los límites contados al descomprimir. Coste: unos 137 KB de binario. En el
residente no cuesta memoria, porque el zip solo se abre en el proceso hijo
que instala: con 1 reloj + 1 monitor, el conjunto de trabajo privado a los
60 s es el mismo que antes, y se cargan los mismos 40 módulos.
