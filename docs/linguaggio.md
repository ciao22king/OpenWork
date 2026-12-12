# Linguaggio OpenWork (`.ow`)

Guida di riferimento. Il codice gira su macOS, Linux e Windows con lo stesso binario `ow`.

## Installazione e primo programma

Installa Rust 1.70+ e Go 1.21+, poi:

```sh
cargo build --release
```

Il binario è `target/release/ow` (su Windows `target/release/ow.exe`). Prova:

```ow
print "Ciao, mondo!"
```

Esegui con:

```sh
ow run hello.ow
```

## Variabili

Le variabili sono legate al blocco in cui sono dichiarate. `let` dichiara, `set` aggiorna.

```ow
let limit = 3
let count = 0

while count < limit {
  print count
  set count = count + 1
}
```

## Tipi

- **Numero**: virgola mobile a doppia precisione. I numeri interi sopra 9007199254740992 (2^53) perdono precisione.
- **Testo**: sequenza di caratteri Unicode.
- **Lista**: sequenza di valori tra parentesi quadre, per esempio `[1, 2, 3]`.
- **Booleano**: `true` o `false`.

```ow
let n = 42
let t = "ciao"
let xs = [1, 2, 3]
let ok = true
print str(n) + " " + t + " " + str(len(xs)) + " " + str(ok)
```

## Operatori

Aritmetica: `+`, `-`, `*`, `/`, `%`. Confronto: `<`, `<=`, `>`, `>=`, `==`, `!=`. Booleani: `and`, `or`, `not`.

`%` mantiene il segno del primo numero, come in C.

```ow
print 7 % 3
print -7 % 3
```

`+` su due testi li concatena. `str(valore)` converte un valore in testo.

## Interpolazione di stringhe

Dentro una stringa, `${...}` vale il valore dell'espressione, convertito in testo come fa `str()`.

```ow
let nome = "Ciao"
print "buongiorno ${nome}, hai ${1 + 2} messaggi"
```

`$` non seguito da `{` resta un `$` normale. Per scrivere `${` letterale si usa `\${`. Una `}` senza `${` prima resta normale. Se l'espressione dentro `${...}` è vuota o non valida, è un errore di sintassi con il numero di riga.

## Istruzioni

### if

```ow
let n = 5
if n > 3 {
  print "grande"
} else {
  print "piccolo"
}
```

### while

```ow
let i = 0
while i < 3 {
  print i
  set i = i + 1
}
```

### for su intervallo

```ow
for i in 0..5 {
  print i
}
```

### for su lista

```ow
let xs = [10, 20, 30]
for x in xs {
  print x
}
```

### break e continue

```ow
let i = 0
while i < 5 {
  set i = i + 1
  if i == 2 { continue }
  if i == 4 { break }
  print i
}
```

## Funzioni

I parametri sono posizionali. Si possono dare valori predefiniti, in fondo alla lista dei parametri.

```ow
fn saluta(nome, titolo = "Sig.") {
  return titolo + " " + nome
}
print saluta("Rossi")
print saluta("Bianchi", "Dott.")
```

La ricorsione è permessa. Le chiamate annidate si fermano dopo 384, per non traboccare lo stack nativo.

```ow
fn fib(n) {
  if n <= 1 { return n }
  return fib(n - 1) + fib(n - 2)
}
print fib(10)
```

## try e catch

`try { ... } catch nome { ... }` esegue il primo blocco. Se si verifica un errore di runtime, esegue il secondo con `nome` legato al messaggio dell'errore (un testo). Gli errori di sintassi non vengono catturati.

```ow
try {
  print read("mancante.txt")
} catch e {
  print "non ho potuto leggere: " + e
}
```

Un errore dentro una funzione chiamata dal `try` viene catturato. Un errore dentro il `catch` ferma il programma.

## Input e output

`print` scrive su standard output. `input()` e `input(prompt)` leggono una riga da standard input; il prompt va su standard error.

```ow
let line = input()
print "hai scritto: " + line
```

## Lettura di file

`read(percorso)` restituisce il contenuto di un file come testo. In caso di errore produce un errore di runtime.

```ow
try {
  let t = read("dati.txt")
  print t
} catch e {
  print "errore: " + e
}
```

## Gestione degli errori e codici di uscita

`ow check file.ow` valida il codice senza eseguirlo. `ow run` esegue. In caso di errore viene stampato il messaggio con la riga sorgente e il programma termina con codice 1.

```ow
try {
  let x = num("non numero")
  print x
} catch e {
  print "errore catturato: " + e
}
```

## Builtin

### Testo

| Nome | Argomenti | Restituisce | Errore |
| --- | --- | --- | --- |
| `str(v)` | un valore | il valore come testo | mai |
| `num(t)` | testo | il testo come numero | testo non numerico |
| `upper(t)` | testo | testo in maiuscolo | argomento non testo |
| `lower(t)` | testo | testo in minuscolo | argomento non testo |
| `trim(t)` | testo | testo senza spazi ai bordi | argomento non testo |
| `len(t)` | testo | numero di caratteri Unicode | argomento non testo o lista |
| `contains(t, parte)` | due testi | `true` se `t` contiene `parte` | secondo argomento non testo |
| `starts(t, prefisso)` | due testi | `true` se `t` inizia con `prefisso` | argomento non testo |
| `ends(t, suffisso)` | due testi | `true` se `t` finisce con `suffisso` | argomento non testo |
| `replace(t, da, a)` | tre testi | `t` con ogni `da` cambiato in `a` | argomento non testo |
| `split(t)` / `split(t, sep)` | testo, separatore opzionale | lista di parti; senza separatore divide sugli spazi | separatore vuoto |
| `join(lista, sep)` | lista, testo | testo ottenuto unendo gli elementi | primo argomento non lista |
| `index(t, parte)` | due testi | posizione di `parte` in `t`, `-1` se assente | secondo argomento non testo |
| `repeat(t, n)` | testo, numero | `t` ripetuto `n` volte | `n` negativo o non intero; risultato sopra 10 MB |
| `sub(t, inizio, lunghezza)` | testo, due numeri | `lunghezza` caratteri di `t` da `inizio` | `inizio` o `lunghezza` negativi o non interi; fuori dal testo |

### Liste

| Nome | Argomenti | Restituisce | Errore |
| --- | --- | --- | --- |
| `len(lista)` | lista | numero di elementi | argomento non testo o lista |
| `contains(lista, v)` | lista, valore | `true` se la lista contiene `v` | primo argomento non lista |
| `index(lista, v)` | lista, valore | posizione di `v` nella lista, `-1` se assente | primo argomento non lista |
| `append(lista, v)` | lista, valore | nuova lista con `v` in fondo | primo argomento non lista |

### Numeri

| Nome | Argomenti | Restituisce | Errore |
| --- | --- | --- | --- |
| `abs(n)` | numero | valore assoluto | argomento non numero |
| `sqrt(n)` | numero | radice quadrata | numero negativo |
| `pow(b, e)` | due numeri | `b` elevato a `e` | argomento non numero |
| `clamp(v, min, max)` | tre numeri | `v` limitato all'intervallo | `min` maggiore di `max` |
| `min(a, b)` | due numeri | il minore | argomento non numero |
| `max(a, b)` | due numeri | il maggiore | argomento non numero |
| `gcd(a, b)` | due numeri | massimo comune divisore | argomento non numero |
| `lcm(a, b)` | due numeri | minimo comune multiplo | argomento non numero |

### Esecuzione

| Nome | Argomenti | Restituisce | Errore |
| --- | --- | --- | --- |
| `arg(i)` | numero | argomento da riga di comando a indice `i` | indice fuori range |
| `input()` / `input(prompt)` | prompt opzionale | una riga da standard input | errore di lettura |
| `os()` | nessuno | sistema operativo corrente | mai |
| `home()` | nessuno | cartella home dell'utente | mai |
| `sep()` | nessuno | separatore di percorso del sistema | mai |
| `cwd()` | nessuno | cartella di lavoro corrente | mai |
| `env(nome)` | testo | valore della variabile d'ambiente, o testo vuoto | argomento non testo |
| `open(percorso)` | testo | `true` se il sistema ha aperto il file o la cartella | argomento non testo |
| `read(percorso)` | testo | contenuto del file come testo | file illeggibile |
