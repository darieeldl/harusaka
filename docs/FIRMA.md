# Política de firma de código

Free code signing provided by [SignPath.io](https://about.signpath.io),
certificate by [SignPath Foundation](https://signpath.org).

> Estado: solicitada la firma gratuita para proyectos de código abierto de
> SignPath Foundation. Hasta que se apruebe, las versiones se publican sin
> firmar.

## Qué se firma

- `harusaka.exe` y `harusaka-studio.exe`.
- El instalador, `Harusaka-<versión>-instalador.exe`.

Todo sale de la compilación de GitHub Actions de este repositorio
(`.github/workflows/compilar.yml`), a partir de una etiqueta `v*` de la rama
`main`. Nada compilado en un equipo personal se firma.

## Funciones

- Autor y responsable de las versiones: [@darieeldl](https://github.com/darieeldl).
  Revisa y fusiona cada cambio en `main` y aprueba cada firma.
- Los cambios de otras personas entran solo por pull request revisado.

Las cuentas con acceso a este repositorio y a SignPath usan verificación en
dos pasos.

## Privacidad

Harusaka no envía telemetría ni datos de uso. Solo se conecta a internet para
los datos de los widgets que lo piden (por ejemplo, el clima de
[Open-Meteo](https://open-meteo.com/)), y solo a los dominios que declara cada
widget en su `widget.json`. Una vez al día pregunta a `api.github.com` cuál es
la última versión publicada de Harusaka, para avisar de las nuevas (se puede
apagar en Studio > Ajustes). Harusaka Studio usa WebView2 de Windows y solo
muestra páginas propias, incluidas en el programa.
