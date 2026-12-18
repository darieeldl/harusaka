# Formato `.hwidget` — versión 0 (borrador)

> Estado: **borrador**. Puede cambiar sin aviso hasta que se publique `"format": 1`.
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
  la misma estructura (así se carga `examples/clock`).

### Carpeta de widgets

Los widgets instalados viven en `%APPDATA%\Harusaka\widgets`, una subcarpeta
por widget, cada una con su `widget.json`. Si la carpeta no existe, el motor
la crea al arrancar con el reloj de ejemplo; si existe (aunque esté vacía) no
la toca.

- Se cargan por orden alfabético de subcarpeta, hasta 32 widgets (§7). Los
  archivos sueltos se ignoran.
- Cada widget se carga por separado: si uno falla (JSON roto, componente
  desconocido, límite superado, subcarpeta sin `widget.json`), se avisa con la
  ruta y el motivo, y los demás se cargan igual.
- Cada widget tiene su propia ventana. Se apilan de arriba abajo en el borde
  derecho del área de trabajo del monitor principal, a 24 px del borde y con
  16 px de separación entre ellos; si no caben, se abre otra columna a la
  izquierda.
- «Recargar widgets» (menú de la bandeja) vuelve a leer la carpeta entera. Un
  widget que estaba cargado y ahora falla conserva su versión anterior; uno
  nuevo aparece y uno borrado desaparece.
- Para desarrollo se puede pasar otra carpeta como argumento
  (`harusaka.exe C:\ruta`): una carpeta de widgets o la de un solo widget.

## 2. `widget.json`

```json
{
  "format": 0,
  "id": "dev.harusaka.clock",
  "name": "Clock",
  "version": "1.0.0",
  "size": { "w": 260, "h": 120 },
  "surface": "glass",
  "permissions": { "network": [] },
  "data": {
    "now": { "provider": "time", "every": "1s" }
  },
  "ui": { "type": "text", "value": "{{now.hh}}:{{now.mm}}", "style": "display" }
}
```

| Clave         | Tipo    | Obligatoria | Descripción |
|---------------|---------|-------------|-------------|
| `format`      | número  | sí          | Versión del formato. Este documento define `0`. Un motor rechaza los formatos que no conoce. |
| `id`          | texto   | sí          | Identificador único en notación de dominio invertido (`dev.autor.nombre`). |
| `name`        | texto   | sí          | Nombre visible. |
| `version`     | texto   | sí          | Versión del widget (SemVer). |
| `size`        | objeto  | sí          | `{ "w": …, "h": … }` en píxeles lógicos (96 ppp); el motor escala según los ppp del monitor. |
| `surface`     | texto   | no          | Fondo del widget. `glass` (por defecto): panel oscuro translúcido con esquinas redondeadas y borde sutil. Previstos: `solid`, `none`. |
| `permissions` | objeto  | no          | Ver §6. Sin esta clave, el widget no tiene acceso a red. |
| `data`        | objeto  | no          | Fuentes de datos con nombre (§4). |
| `ui`          | nodo    | sí          | Raíz del árbol de componentes (§3). |

Las claves desconocidas se ignoran, para que un widget pueda declarar cosas de
una versión menor posterior sin romper motores anteriores.

## 3. Componentes

Cada nodo es un objeto con `"type"`. Los contenedores llevan `"children"`.

| Tipo        | Clase       | Descripción |
|-------------|-------------|-------------|
| `column`    | contenedor  | Apila los hijos en vertical. |
| `row`       | contenedor  | Coloca los hijos en horizontal, alineados por la línea base del texto. |
| `grid`      | contenedor  | Rejilla de `columns` columnas. |
| `list`      | contenedor  | Repite una plantilla por cada elemento de una lista de datos (con un máximo de elementos). |
| `spacer`    | hoja        | Espacio flexible o fijo. |
| `text`      | hoja        | Texto con plantilla (`value`) y estilo (`style`). |
| `image`     | hoja        | Imagen de `assets/` o de una URL permitida. |
| `input`     | hoja        | Campo de texto; solo en widgets de acción (buscador, notas rápidas). |
| `bar`       | hoja        | Barra de progreso de ancho completo (`value` de 0 a 100). |
| `ring`      | hoja        | Anillo de progreso (`value` de 0 a 100) con un texto opcional al centro (`label`). |
| `sparkline` | hoja        | Línea pequeña a partir de una serie numérica. |
| `heatmap`   | hoja        | Cuadrícula de intensidades (p. ej. actividad por día). |

Plantillas: cualquier texto puede contener `{{fuente.campo}}`, que se sustituye
por el valor actual. El motor resuelve las referencias al cargar: una fuente o
un campo inexistentes son un error de carga, no un texto vacío en ejecución.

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

## 4. Proveedores de datos

Cada entrada de `data` declara una fuente: `{ "provider": …, "every": … }`.
`every` es un intervalo con unidad: `"30s"`, `"5m"`, `"1h"`.

Una fuente **solo se arranca si algún componente la usa**. Las actualizaciones
se alinean al reloj (con `"1s"`, en cada cambio de segundo; con `"1m"`, en cada
cambio de minuto) y un único planificador del motor despierta al proceso solo
cuando vence alguna.

| Proveedor   | Campos (v0)                                                                 | Intervalo mínimo |
|-------------|-----------------------------------------------------------------------------|------------------|
| `time`      | `hh` (00–23), `mm`, `ss`, `date_long` (fecha larga según el formato regional de Windows) | 1 s |
| `system`    | `cpu`\* (CPU total, %), `mem`\* (memoria física usada, %), `mem_mb` (memoria usada, MB), `disk_free`\* (espacio libre en C:, %). Previstos: batería, red. | 1 s |
| `http-json` | Pide una URL que devuelve JSON y expone rutas dentro de la respuesta. Requiere permiso (§6). | 5 min |
| `apps`      | Aplicaciones instaladas y recientes, para lanzadores.                        | por evento |

\* Campo porcentual (0–100): puede alimentar `bar` y `ring`. Como texto, todos
los campos de `system` son enteros sin decimales.

Los proveedores se **comparten entre widgets**: todas las fuentes `time` con el
mismo `every` leen un único proveedor, y todas las fuentes `system` leen una
única instancia, que se actualiza al `every` más corto que pida cualquiera de
ellas. Sus lecturas se alinean al segundo del reloj, como las de `time`, para
que el motor despierte una sola vez por segundo aunque haya varios widgets.

No hay scripts en v0: las transformaciones que haga falta (formatos de número,
unidades) se ofrecerán como campos del proveedor o filtros declarativos, nunca
como código del widget.

## 5. Estilos y tema

El texto no lleva fuente, tamaño ni color: lleva un **estilo por nombre**, y el
**tema global** del motor decide su aspecto. Así todos los widgets casan entre
sí y con Windows, y el usuario puede cambiar el tema de una vez.

| Estilo    | Uso                     | Tema por defecto |
|-----------|-------------------------|------------------|
| `display` | Cifra o dato principal  | Segoe UI Variable Display, seminegrita, 48 |
| `title`   | Títulos                 | Segoe UI Variable Display, seminegrita, 20 |
| `body`    | Texto normal            | Segoe UI Variable Text, normal, 14 |
| `caption` | Texto secundario        | Segoe UI Variable Text, normal, 14, atenuado |

## 6. Permisos

Todo está bloqueado salvo lo que el widget declara y el usuario acepta al
instalarlo:

```json
"permissions": { "network": ["api.example.com", "*.example.org"] }
```

- `network`: dominios a los que pueden ir `http-json` e `image`. Solo HTTPS.
  Una URL fuera de la lista falla aunque esté escrita en el widget.
- No hay acceso a archivos locales, al portapapeles ni a otros procesos.

## 7. Límites que impone el motor

El motor protege su presupuesto de memoria y CPU frente a cualquier widget.
Superar un límite es un error de carga (o, en ejecución, el dato se descarta):

| Límite                              | Valor v0 |
|-------------------------------------|----------|
| Tamaño de `widget.json`             | 256 KB |
| Nodos en el árbol `ui`              | 256 |
| Profundidad del árbol `ui`          | 16 niveles (el JSON en sí, 128: límite de `serde_json`) |
| `size.w`, `size.h`                  | 40–1600 px lógicos |
| Intervalo mínimo de cada proveedor  | ver §4 |
| `value` de `bar` y `ring`           | 0–100 |
| Widgets cargados a la vez           | 32 (los siguientes se avisan y no se cargan) |
| Peso total de `assets/`             | 2 MB; no se admiten enlaces simbólicos |
| Imagen decodificada                 | se reduce al tamaño final al cargar; máximo 1024×1024 (propuesto) |
| Respuesta de `http-json`            | 256 KB (propuesto) |

## 8. Versionado

`"format"` marca la versión del formato. Dentro de una versión los cambios son
compatibles hacia atrás (nuevas claves opcionales, nuevos componentes). Un
cambio incompatible sube `format`, y el motor sigue leyendo las versiones
anteriores que soporte.

---

## Anexo: estado de la implementación (Prototipo 4)

El motor actual implementa lo que usan `examples/clock` y `examples/system`:
`column`, `row`, `text`, `bar`, `ring`; estilos `display` y `caption`;
`surface: "glass"`; `size`; proveedores `time` (`hh`, `mm`, `ss`,
`date_long`) y `system` (`cpu`, `mem`, `mem_mb`, `disk_free`) con `every`; y
la carpeta de widgets. Lee carpetas (todavía no el zip). Cualquier otro
componente, estilo o proveedor produce un error de carga claro («aún no
implementado»).

Sobre `glass`: con una ventana con capas (`UpdateLayeredWindow`) Windows no
aplica el desenfoque Acrylic/Mica del sistema. Por eso el motor dibuja él
mismo el fondo de escritorio del monitor principal, reducido y desenfocado,
detrás del tinte oscuro. Solo con los modos de ajuste Rellenar y Estirar; con
otro modo, sin imagen o ante un error, el panel es translúcido sin
desenfoque, como antes.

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
