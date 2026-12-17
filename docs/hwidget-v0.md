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
| `bar`       | hoja        | Barra de progreso (`value` de 0 a 1). |
| `ring`      | hoja        | Anillo de progreso (`value` de 0 a 1). |
| `sparkline` | hoja        | Línea pequeña a partir de una serie numérica. |
| `heatmap`   | hoja        | Cuadrícula de intensidades (p. ej. actividad por día). |

Plantillas: cualquier texto puede contener `{{fuente.campo}}`, que se sustituye
por el valor actual. El motor resuelve las referencias al cargar: una fuente o
un campo inexistentes son un error de carga, no un texto vacío en ejecución.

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
| `system`    | CPU, memoria, disco, batería, red (por definir)                              | 2 s |
| `http-json` | Pide una URL que devuelve JSON y expone rutas dentro de la respuesta. Requiere permiso (§6). | 5 min |
| `apps`      | Aplicaciones instaladas y recientes, para lanzadores.                        | por evento |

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
| Profundidad de anidamiento del JSON | 64 |
| `size.w`, `size.h`                  | 40–1600 px lógicos |
| Intervalo mínimo de cada proveedor  | ver §4 |
| Peso total de `assets/`             | 2 MB (propuesto) |
| Imagen decodificada                 | se reduce al tamaño final al cargar; máximo 1024×1024 (propuesto) |
| Respuesta de `http-json`            | 256 KB (propuesto) |

## 8. Versionado

`"format"` marca la versión del formato. Dentro de una versión los cambios son
compatibles hacia atrás (nuevas claves opcionales, nuevos componentes). Un
cambio incompatible sube `format`, y el motor sigue leyendo las versiones
anteriores que soporte.

---

## Anexo: estado de la implementación (Prototipo 1)

El motor actual implementa solo lo que usa `examples/clock`: `column`, `row`,
`text`; estilos `display` y `caption`; `surface: "glass"`; `size`; proveedor
`time` con `every` y los campos `hh`, `mm`, `ss` y `date_long`. Lee una
carpeta (todavía no el zip). Cualquier otro componente, estilo o proveedor
produce un error de carga claro («aún no implementado»).

Sobre `glass`: con una ventana con capas (`UpdateLayeredWindow`) Windows no
aplica el desenfoque Acrylic/Mica del sistema, así que de momento es un panel
translúcido sin desenfoque.

### Lectura del JSON: sin dependencias

El motor usa un lector JSON propio (`src/json.rs`, ~300 líneas con pruebas)
que produce un árbol de valores genérico. Medido en build release (LTO,
`opt-level = "s"`), frente a la misma lógica con `serde_json` 1.0.157
(`serde_json::Value`, sin derive):

| Variante                         | Binario       | Crates nuevos |
|----------------------------------|---------------|---------------|
| Lector propio                    | 178.688 B     | 0 |
| `serde_json::Value`              | 197.632 B (+18,5 KB) | serde, serde_core, serde_derive (en compilación), serde_json, itoa, memchr, ryu… |

En memoria no hay diferencia apreciable: el JSON se lee una vez al cargar y el
árbol de valores se libera en cuanto se construye el widget.

Además, el lector propio convierte los números sin `str::parse::<f64>`, que
por sí solo añadía 17 KB; la conversión es exacta para mantisas < 2⁵³ y
exponentes decimales de ±22, lo que cubre los valores de un widget.
