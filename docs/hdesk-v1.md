# Formato `.hdesk` — versión 1

Un escritorio de Harusaka en un archivo: sus widgets, dónde va cada uno, sus
fondos y colores y, si quien lo comparte lo marca, el fondo de pantalla. Se
hace y se abre en Harusaka Studio > Escritorio («Compartir» y «Abrir uno…»), o
con doble clic. Lo escribe y lo lee `src/share.rs`.

Es un **zip** con solo estos archivos. Con cualquier otro dentro, no se abre:

| Archivo | Qué es | Límite |
| --- | --- | --- |
| `desk.json` | El escritorio (abajo). Obligatorio. | 64 KB |
| `widgets/0.hwidget`, `widgets/1.hwidget`… | Cada widget, en su [paquete de siempre](hwidget-v1.md). | 32 widgets, cada uno con los límites de `.hwidget` |
| `wallpaper.jpg` | El fondo de pantalla, en JPEG. Opcional. | 16 MB |

El archivo entero no pasa de 64 MB.

## `desk.json`

```json
{
  "format": 1,
  "name": "Tarde en el bosque",
  "author": "Lucía",
  "screen": { "w": 1920, "h": 1032 },
  "color": "#E9B44C",
  "copias": [
    {
      "widget": "dev.harusaka.clock", "x": 40, "y": 40,
      "panel": "#173229", "degradado": { "hasta": "#2F5140", "hacia": "abajo" }
    }
  ]
}
```

- `name` y `author` (opcional): texto en una línea, 40 caracteres como máximo.
  `author` lo escribe quien comparte: no está comprobado.
- `screen`: el tamaño de la zona de trabajo (la pantalla sin la barra de
  tareas) a escala 1. `x` e `y` de cada copia se cuentan desde su esquina, en
  las mismas unidades. Una copia sin `x` ni `y` va a un hueco libre.
- `copias`: como en `escritorio.json`, con `widget` igual al `id` de uno de los
  paquetes.

## Qué no lleva nunca

El texto de las notas, las ciudades y zonas horarias elegidas, los atajos ni el
buscador. De los ajustes de cada copia, solo los de tipo `choice` (una opción de
una lista del propio widget). El fondo de pantalla se vuelve a codificar al
compartirlo, sin los datos que guarda una cámara.

## Al abrirlo

- Cada widget pasa las mismas comprobaciones que al instalarlo suelto. No puede
  ejecutar programas ni leer archivos.
- Se ven los sitios de internet de cada widget, y se puede quitar cualquiera.
  Solo se instala el que se ha visto y aceptado.
- Un widget con el mismo `id` que uno ya instalado no lo sustituye: se usa el
  que ya había.
- En una pantalla de otro tamaño, lo que estaba cerca de un borde guarda su
  distancia a él, lo del centro sigue en el centro, y nada queda fuera ni encima
  de otro.
- Con «Los de mi fondo» (o «El mío», si trae fondo de pantalla), los paneles de
  color y el color de Harusaka pasan al tono del fondo propio.
- El escritorio que había se guarda antes de cambiar.
- Un fondo de pantalla animado o una presentación no se cambia nunca.
