<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/logotipo-oscuro.svg">
    <img src="assets/logo/logotipo-claro.svg" alt="Harusaka" width="278" height="60">
  </picture>
</h1>

[English](README.md) · **Español**

**La forma más fácil y ligera de tener un escritorio bonito en Windows 11, y de pasárselo a un amigo.**

![Un escritorio de noche con un reloj sakura, la fecha, una frase y un reproductor de música](docs/img/pink-night-es.jpg)

**[Descargar para Windows 11](https://github.com/darieeldl/harusaka/releases/latest)** · Gratis y de código abierto · Sin anuncios, cuentas ni seguimiento

Harusaka pone widgets sobre tu escritorio: relojes, el monitor del sistema, el
clima o un buscador de apps que se abre con un atajo. Funciona con el fondo que
tengas, también con fondos animados (Wallpaper Engine, Lively…), y los paneles
se ven a través, con el fondo desenfocado.

- **Veinte widgets** para empezar, que se instalan con un clic.
- **Crea los tuyos** en un editor visual, sin código.
- **Comparte tu escritorio entero** en un archivo. Quien lo abre lo ve antes de
  usarlo, y el suyo queda guardado.
- **Seguro por diseño:** los widgets no ejecutan código, y ves a qué webs se
  conecta cada uno antes de usarlo.

## Prueba uno de estos

Instala Harusaka, descarga uno y haz doble clic. El fondo de pantalla va
incluido.

| ![Noche rosa](docs/img/pink-night-es.jpg) | ![Bosque tranquilo](docs/img/quiet-forest-es.jpg) | ![Luz suave](docs/img/soft-light-es.jpg) |
|:---:|:---:|:---:|
| [Noche rosa](https://github.com/darieeldl/harusaka/raw/main/desktops/pink-night.hdesk) | [Bosque tranquilo](https://github.com/darieeldl/harusaka/raw/main/desktops/quiet-forest.hdesk) | [Luz suave](https://github.com/darieeldl/harusaka/raw/main/desktops/soft-light.hdesk) |

Las fotos enseñan lo que lleva cada archivo: widgets publicados, dibujados por
Harusaka con una canción y un clima de muestra.

## Ligero de verdad

Un solo proceso, sin navegador dentro. Medido en un equipo con Windows 11 y un reloj y un monitor del sistema
en pantalla:

| | |
|---|---|
| Memoria (conjunto de trabajo privado) | unos 4,6 MB |
| CPU en reposo | menos de 0,1 % de un núcleo |
| Tamaño de Harusaka y Studio | 2,3 MB (más el desinstalador) |

Cada widget más cuesta unos cientos de KB. Las mediciones completas, con el
método, están en [CLAUDE.md](CLAUDE.md#mediciones-base).

## Instalar

1. Descarga `Harusaka-<versión>-instalador.exe` de
   [Versiones](https://github.com/darieeldl/harusaka/releases).
2. Ábrelo y elige el idioma. No pide administrador: se instala solo para tu usuario.

Necesita Windows 11 (64 bits).

> **Aviso:** todavía no está firmado. Windows mostrará un aviso azul
> (SmartScreen): pulsa «Más información» y «Ejecutar de todas formas». Si tienes activado
> *Control inteligente de aplicaciones* (Smart App Control), Windows no
> dejará abrirlo hasta que esté firmado; estamos en ello. Ver
> [docs/FIRMA.md](docs/FIRMA.md).

## Usar

- **Mover un widget:** arrástralo. Clic derecho para sus opciones (ajustes,
  fondo claro, oscuro o de color y su transparencia, otra copia, quitarlo,
  bloquear la posición).
- **Notas** (se instala desde «Widgets», en Studio): apunta algo con un clic o con `Alt+N`; se guarda solo, en un
  archivo de texto de tu equipo.
- **Buscador:** `Alt+Espacio` abre apps o busca en la web. El atajo se cambia
  en Harusaka Studio.
- **Harusaka Studio** (en el menú Inicio o en el icono de la bandeja):
  tus widgets en una miniatura del escritorio, una galería para añadir más y
  los ajustes, como el idioma o iniciar con Windows.
- **Varios escritorios:** guarda más de una composición y cambia de una a otra
  en Studio. **Compartir** mete la tuya en un archivo `.hdesk`: los widgets, su
  sitio y sus colores, y tu fondo de pantalla solo si lo marcas. Nunca lleva tus
  notas, tu ciudad ni tus archivos. Quien lo abre lo ve antes de usarlo, y su
  escritorio queda guardado.
- **Instalar un widget:** doble clic en un archivo `.hwidget`, o «Instalar
  widget…» en el icono de la bandeja.

Harusaka está en inglés y en español. Se cambia cuando quieras en Studio >
Ajustes > Idioma.

## Crear widgets

Un widget es un archivo `.hwidget`: un zip con un `widget.json` que describe
qué datos usa y cómo se dibujan, más sus imágenes. No ejecuta código, y solo
puede conectarse a los dominios que declara.

- **Sin programar:** en Harusaka Studio, «Widgets» > «Crear widget». Eliges por
  dónde empezar, añades piezas (hora, clima, imágenes, gráficas…) y cambias
  cada una con un clic. Se guarda solo, aparece en tu escritorio y puedes
  compartirlo como archivo.
- **Con tu IA, o escribiendo:** el botón «Código e IA» del editor prepara las
  instrucciones para pedírselo a la IA que uses (Studio no se conecta a
  ninguna), y enseña el `widget.json` junto al dibujo para cambiarlo a mano.
- A mano: [docs/primer-widget.md](docs/primer-widget.md), «Tu primer
  widget», un reloj en unos minutos. Harusaka recarga el widget cada vez que
  guardas su `widget.json`, y si algo está mal lo avisa con la línea y la
  columna.
- Compártelo en el [catálogo de widgets](https://github.com/darieeldl/harusaka-widgets)
  y cualquiera podrá instalarlo desde Studio.
- Los escritorios compartidos: [docs/hdesk-v1.md](docs/hdesk-v1.md).
- El formato, versión 1: [docs/hwidget-v1.md](docs/hwidget-v1.md). Es
  estable: las versiones futuras de Harusaka seguirán leyendo los widgets del
  formato 1.
- Ejemplos para empezar: [examples/](examples/).

## Compilar

Con Rust estable (`stable-msvc`):

```
cargo build --release --workspace
```

El instalador se crea con
[Inno Setup 6](https://jrsoftware.org/isinfo.php):
`powershell -ExecutionPolicy Bypass -File installer\build.ps1`.

Hoja de ruta: [docs/PROXIMOS-PASOS.md](docs/PROXIMOS-PASOS.md).

## Privacidad

Sin telemetría. Harusaka solo se conecta a internet para:

- Los datos de los widgets que lo piden (por ejemplo, el clima de
  [Open-Meteo](https://open-meteo.com/)), y solo a los dominios que declara
  cada widget.
- Buscar una ciudad, cuando la escribes en los ajustes de un widget
  (Open-Meteo).
- El catálogo de widgets en GitHub, cuando lo abres en Studio.
- Una vez al día, preguntar a GitHub si hay una versión nueva de Harusaka o de
  tus widgets. Se puede apagar en Harusaka Studio > Ajustes.

## El mejiro

<img src="assets/mascota/mejiro-rama.svg" alt="Un mejiro en píxeles, posado en una rama de cerezo" width="120" height="120" align="left">

La mascota de Harusaka es un mejiro: el pajarito verde, con un anillo blanco en
el ojo, que en primavera visita los cerezos de Japón. Lo verás en Harusaka
Studio, saludando la primera vez, buscando cuando no hay resultados o durmiendo
si Harusaka no está en marcha.

<br clear="left">

## Licencia

- Harusaka y Harusaka Studio: [GPL-3.0](LICENSE).
- El formato `.hwidget` y los ejemplos: [Apache-2.0](examples/LICENSE).
- El logo: puedes usarlo para hablar de Harusaka, pero no en otros programas
  ni en versiones modificadas (ver [assets/logo/LICENSE](assets/logo/LICENSE)).
  El mejiro, igual (ver [assets/mascota/LICENSE](assets/mascota/LICENSE)).
