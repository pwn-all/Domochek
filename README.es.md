<div align="center">

<img src="web/public/icon.svg" width="84" alt="">

# Domochek

**Tu casa en 3D, gestionada por tu propio hub.**

Dibuja tu casa, coloca cada dispositivo donde está de verdad y contrólalo todo desde una Raspberry Pi. Código abierto, funciona en local y sin necesidad de la nube.

[English](README.md) · [Русский](README.ru.md) · **Español**

[![Licencia: MIT o Apache-2.0](https://img.shields.io/badge/licencia-MIT%20%7C%20Apache--2.0-ee7f4b)](#licencia) [![Linux | Android](https://img.shields.io/badge/funciona%20en-Linux%20%7C%20Android-2b2623)](#instalación-con-un-solo-comando) [![Los datos se quedan en casa](https://img.shields.io/badge/datos-se%20quedan%20en%20casa-3b7743)](docs/security.md)

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/floor.jpg"><img src="docs/images/home.jpg" alt="La casa en 3D con sus widgets"></picture>

<img src="docs/images/alarms.jpg" width="29%" alt="Una fuga de agua y el aire viciado, visibles en las habitaciones"> <img src="docs/images/editor.jpg" width="29%" alt="El editor de planos"> <img src="docs/images/energy.jpg" width="29%" alt="Un año de electricidad"> <img src="docs/images/phone.jpg" width="8.4%" alt="La aplicación en un teléfono">

</div>

## Instalación con un solo comando

En una Raspberry Pi 4 o 5, una Orange Pi o cualquier otro ordenador de 64 bits (ARM o x86) con Debian 12, Raspberry Pi OS 12, Ubuntu 24.04 o una versión posterior:

```sh
curl -fsSL https://github.com/pwn-all/Domochek/releases/latest/download/get.sh | sudo bash
```

Abre **http://domochek.local**, crea tu cuenta y dibuja tu casa o date una vuelta por la casa de demostración. Hazlo enseguida: quien abre primero un hub nuevo se convierte en su propietario. Después se actualiza en *Settings → Updates* o con el mismo comando.

**En Android**, un teléfono, una tableta o un TV box que ya nadie usa se convierte en el centro: instala `domochek-…-android.apk` desde las [versiones publicadas](https://github.com/pwn-all/Domochek/releases/latest) y pulsa *Switch on*. Requiere Android 10 o posterior; [qué cambia allí](docs/guide.md#a-hub-on-android) (en inglés).

Instalación manual, copias de seguridad, desinstalación y HTTPS: [guía](docs/guide.md) (en inglés). Compilarlo tú mismo: [tres comandos](CONTRIBUTING.md#build-and-run) (en inglés).

## Qué puede hacer

- **Una casa en lugar de una lista.** Dibuja las plantas, las habitaciones, el tejado y el jardín, y el modelo 3D sigue el plano. Las lámparas iluminan sus habitaciones, las puertas se abren, el robot aspirador se mueve y, si fuera llueve, también llueve sobre la casa.
- **Funciona con lo que ya tienes.** Más de 100 conectores, entre ellos Shelly, Hue, Bosch, LG, Samsung, Daikin y Tesla, además de Matter, Zigbee2MQTT, Bluetooth y Home Assistant.
- **La energía, a la vista.** El sol, la red, la batería y el coche en un flujo en directo. Electricidad, agua y gas con su coste durante años y exportación a CSV.
- **Seguridad.** Cámaras en directo y lo que han detectado, cerraduras y portones, y alarmas de fugas, humo y gas. La cuenta de vigilante solo permite mirar, y tú ves qué grabaciones se han abierto.
- **Voz y chat.** «Kitchen lights to 40%», «Is a window open?». El hub lo entiende por sí mismo, sin la nube; de momento, en inglés y ruso.
- **Automatizaciones, complementos y asistentes.** Reglas con condiciones y escenas, complementos aislados en cualquier lenguaje, y Claude u otros asistentes a través de MCP.
- **Una aplicación en cada pantalla.** Teléfono, plegable, tableta y ordenador, en modo claro y oscuro. HTTPS que aceptan todos los dispositivos. La interfaz está en inglés y ruso; [añadir el español](docs/translating.md) consiste en traducir frases, sin tocar el código.

Los conectores se han escrito a partir de la documentación de los fabricantes y se han probado con respuestas grabadas y simuladores, todavía no con aparatos reales.

## Documentación (en inglés)

- [Guía](docs/guide.md): instalación, HTTPS, cuentas y todas las funciones
- [Dispositivos compatibles](docs/SUPPORTED.md): marcas y cómo se conecta cada una
- [Seguridad](docs/security.md): qué se protege, la auditoría y los riesgos que quedan; [avisar de un problema](SECURITY.md)
- [Complementos](docs/plugins.md): escribe el tuyo en diez minutos
- [Idiomas](docs/translating.md): traduce la interfaz sin programar
- [Contribuir](CONTRIBUTING.md): compilar, probar y enviar un cambio

## Licencia

Software libre y de código abierto bajo [MIT](LICENSE-MIT) o [Apache-2.0](LICENSE-APACHE), a tu elección. No se vende y se ofrece sin garantía. Las nubes de los fabricantes tienen [sus propias condiciones](docs/SUPPORTED.md#terms-of-the-makers); ninguno de ellos ha fabricado, comprobado ni avalado Domochek.
