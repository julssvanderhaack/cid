# Guía de lo nuevo en Cid

Esta guía enseña, con capturas, las herramientas que llegan en la próxima versión de Cid: para qué sirve cada una, dónde está y cómo se usa. Todas se pueden buscar también en la paleta de órdenes (Ctrl+Shift+P) por su nombre.

- [Moverse y seleccionar](#moverse-y-seleccionar)
  - [Partes de palabra](#partes-de-palabra)
  - [Ampliar y reducir la selección](#ampliar-y-reducir-la-selección)
  - [Desplazarse con el botón del medio](#desplazarse-con-el-botón-del-medio)
- [Ver lo que no se ve](#ver-lo-que-no-se-ve)
  - [Caracteres invisibles o que engañan](#caracteres-invisibles-o-que-engañan)
  - [El lenguaje de lo que pegas](#el-lenguaje-de-lo-que-pegas)
- [Entender el código](#entender-el-código)
  - [Cuántas veces se usa cada función](#cuántas-veces-se-usa-cada-función)
  - [Quién llama a esto y a qué llama](#quién-llama-a-esto-y-a-qué-llama)
  - [Los resultados de una búsqueda en una pestaña](#los-resultados-de-una-búsqueda-en-una-pestaña)
- [La historia de un fichero](#la-historia-de-un-fichero)
  - [Línea de tiempo](#línea-de-tiempo)
  - [Fusionar conflictos a tres bandas](#fusionar-conflictos-a-tres-bandas)
- [La ventana](#la-ventana)
  - [El candado de la vista partida](#el-candado-de-la-vista-partida)
  - [Disposiciones con nombre](#disposiciones-con-nombre)
  - [Procesos de Cid](#procesos-de-cid)

---

## Moverse y seleccionar

### Partes de palabra

Ctrl+← y Ctrl+→ saltan palabras enteras. Con **Ctrl+Alt+← y Ctrl+Alt+→** el cursor se para también dentro de la palabra, en cada parte de `parseHttpResponse` o de `leer_fichero_entero`. Si añades **Shift**, va seleccionando parte a parte.

![Seleccionando «Http» dentro de parseHttpResponse](capturas/guia-partes.png)

Sirve para cambiar solo un trozo de un nombre largo sin tener que ir letra a letra.

### Ampliar y reducir la selección

**Alt+Shift+→** amplía la selección paso a paso, desde donde está el cursor:

1. la palabra;
2. lo que hay entre comillas;
3. lo que hay dentro de los paréntesis, corchetes o llaves, y después con ellos;
4. la línea entera;
5. el párrafo o el bloque;
6. todo el documento.

**Alt+Shift+←** deshace el último paso. Así se selecciona en un par de pulsaciones, por ejemplo, todos los argumentos de una llamada.

![La selección ampliada hasta el contenido de los paréntesis](capturas/guia-ampliar.png)

También están en la paleta como «Ampliar la selección» y «Reducir la selección», y se pueden cambiar de tecla en Ajustes → Atajos de teclado.

### Desplazarse con el botón del medio

Haz **clic con el botón del medio** (la rueda) sobre el texto y suéltalo. Aparece un círculo con dos flechas; desde ese momento, cuanto más alejes el ratón hacia arriba o hacia abajo, más rápido se desplaza el texto. Un clic o cualquier tecla lo para.

![El indicador del desplazamiento automático](capturas/guia-autodesplazar.png)

Es cómodo para leer un fichero largo sin estar girando la rueda.

---

## Ver lo que no se ve

### Caracteres invisibles o que engañan

Algunos caracteres no se ven o se parecen tanto a otros que pasan por ellos:

- los espacios de anchura cero;
- los que cambian el sentido del texto, como el que obliga a escribir de derecha a izquierda;
- los espacios raros (el de no separación, el estrecho…);
- las letras de otros alfabetos idénticas a las nuestras, como la «а» cirílica en mitad de una palabra latina.

Cid los encierra en un recuadro: **rojo** los que cambian el sentido del texto, **amarillo** las letras que se confunden y **gris** los demás. Si pasas el ratón por encima, te dice qué carácter es y su código.

![Recuadros sobre caracteres invisibles y la explicación al pasar el ratón](capturas/guia-unicode.png)

Así se descubren el texto pegado de una web que trae caracteres de más y el código que dice una cosa y hace otra. Se quita en **Ajustes → Apariencia → Editor → «Marcar caracteres invisibles o que engañan»**.

### El lenguaje de lo que pegas

Si pegas código en una pestaña nueva sin guardar, Cid mira qué parece y le pone el lenguaje, con sus colores, sin que tengas que elegirlo. En la barra de abajo avisa de lo que ha hecho, por ejemplo «Parece Python».

![Código Python pegado en una pestaña nueva, ya con sus colores](capturas/guia-detectar-lenguaje.png)

Reconoce Rust, Python, C, C++, Java, Go, JavaScript, TypeScript, shell, SQL, HTML, CSS, JSON, YAML, TOML, Markdown, Ada, PHP, Ruby y Lua. Si no está seguro, lo deja como texto. Si se equivoca, el lenguaje se cambia en la esquina de abajo a la derecha.

---

## Entender el código

### Cuántas veces se usa cada función

Con un servidor de lenguaje en marcha (por ejemplo clangd o rust-analyzer), Cid escribe al final de la línea de cada función cuántas veces se usa en el proyecto: «4 referencias», «1 referencia», «0 referencias». En la cuenta no entra la propia definición.

![Las referencias al lado de cada función](capturas/guia-referencias.png)

Un «0 referencias» suele ser código que sobra. Los números se ponen al día cuando dejas de escribir. Se quita en **Ajustes → Apariencia → Editor → «Cuántas veces se usa cada función (servidor de lenguaje)»**.

### Quién llama a esto y a qué llama

Pon el cursor en el nombre de una función y abre el menú del botón derecho:

![Las dos órdenes en el menú del editor](capturas/guia-menu-llamadas.png)

- **Quién llama a esto** (Alt+Shift+H) lista las funciones que la usan.
- **A qué llama esto** lista las funciones que ella usa.

![Las funciones que llaman a sumar](capturas/guia-quien-llama.png)

![Las funciones a las que llama informe](capturas/guia-a-que-llama.png)

A la derecha de cada una sale el fichero y la línea, y «×2» si la llamada se repite. Escribe para filtrar e Intro para ir allí. Hace falta un servidor de lenguaje que lo sepa hacer, como clangd o rust-analyzer.

### Los resultados de una búsqueda en una pestaña

En **Buscar en el proyecto** (Ctrl+Shift+F), el botón con forma de pestañas que hay al lado del resumen («12 resultados en 3 ficheros») abre los resultados en una pestaña normal. Ahí puedes:

- leerlos con calma, con las coincidencias resaltadas;
- buscar dentro de ellos;
- dejarlos abiertos mientras haces otra búsqueda.

Un **doble clic** en una línea te lleva a ese sitio del fichero.

![Los resultados de una búsqueda en su propia pestaña](capturas/guia-busqueda-pestana.png)

---

## La historia de un fichero

### Línea de tiempo

**Cid → Línea de tiempo…** junta en una sola lista, de lo más nuevo a lo más viejo, todo lo que se sabe del fichero:

- las copias que Cid guarda cada vez que guardas («Guardado»);
- los commits de git que lo tocaron, con el autor y el mensaje. La lista sigue al fichero aunque haya cambiado de nombre.

![La línea de tiempo de un fichero](capturas/guia-linea-tiempo.png)

Al elegir un commit puedes:

- **Comparar con lo de ahora**: abre las diferencias entre esa versión y lo que tienes;
- **Ver el commit**: abre el commit entero;
- **Volver a esa versión**: pone ese contenido en el editor. Ctrl+Z lo deshace.

![Comparando la versión de un commit con la actual](capturas/guia-linea-tiempo-comparar.png)

### Fusionar conflictos a tres bandas

Cuando un `git merge` deja conflictos, encima de cada uno aparecen unos botones. El nuevo es **Fusionar…**; la misma ventana se abre también con «Fusionar los conflictos…» en la paleta.

![Un conflicto con sus botones, entre ellos «Fusionar…»](capturas/guia-conflictos.png)

Se abre una ventana con tres columnas:

- **Lo mío**: tu rama;
- **Base**: cómo estaba antes de que las dos ramas se separaran;
- **Lo suyo**: la rama que estás fusionando.

Ver la base ayuda a entender qué cambió cada uno. En cada conflicto eliges qué se queda:

- Lo mío;
- Lo suyo;
- Los dos;
- Los dos, lo suyo primero;
- La base.

Abajo, **Todo lo mío** y **Todo lo suyo** los resuelven todos de golpe.

![La ventana de fusión con las tres columnas](capturas/guia-fusionar.png)

**Aplicar al fichero** pone el resultado en el editor; después se guarda como siempre. Ctrl+Z lo deshace entero.

---

## La ventana

### El candado de la vista partida

Con la vista partida abierta, el **candado** de la cabecera del panel de la derecha ata los dos paneles: lo que desplaces en uno se desplaza igual en el otro. Es útil para comparar a ojo dos ficheros parecidos o dos trozos del mismo. Otro clic lo suelta.

![Los dos paneles desplazándose a la vez con el candado echado](capturas/guia-candado.png)

### Disposiciones con nombre

Una disposición recuerda cómo tienes la ventana:

- si la barra lateral está abierta, qué pestaña muestra (explorador, git, buscar…) y su ancho;
- si el terminal está abierto y su alto;
- si el panel de Claude está abierto y su ancho;
- si la vista partida está abierta.

Para crear una, colócalo todo a tu gusto y elige **Cid → Disposiciones → Guardar la disposición actual…**. Ponle un nombre, como «Programar con terminal» o «Escribir sin distracciones». Después, al elegirla en ese mismo menú, la ventana vuelve a quedar así. Las que sobren se quitan en **Disposiciones → Borrar**.

![El menú de disposiciones](capturas/guia-disposiciones.png)

### Procesos de Cid

**Cid → Procesos de Cid…** enseña todo lo que Cid ha puesto en marcha:

- los terminales;
- los servidores de lenguaje;
- las tareas;
- lo que se lanza desde ellos.

De cada proceso se ve cuánta CPU y memoria gasta.

![La lista de procesos de Cid](capturas/guia-procesos.png)

Para quitar uno que se ha quedado colgado o que gasta demasiado:

- **Parar** le pide que acabe;
- si no hace caso, **Matar** lo cierra a la fuerza.

La lista se actualiza sola cada segundo. Por ahora solo funciona en Linux.
