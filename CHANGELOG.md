# Changelog

## Unreleased

### Aggiunte

- Nuovo `ow new <cartella> --lang <linguaggio>` crea un progetto minimo funzionante per uno dei diciannove linguaggi supportati (python, javascript, typescript, ruby, perl, php, java, kotlin, csharp, swift, dart, go, c, cpp, rust, lua, r, elixir, shell): stampa un saluto, legge un argomento e il file `data.txt` del progetto. Per C# genera anche `app.csproj`; per Rust genera `Cargo.toml`; per Java genera `Main.java` senza package. Linguaggio sconosciuto: elenco dei valori validi ed exit 1. Cartella esistente e non vuota: errore chiaro, nessuna scrittura. Aggiunto `docs/esempi.md` con esempi copiabili.

- Nuovo comando `ow languages` (con `--json`, `--wide`) che elenca i diciannove linguaggi supportati, le estensioni, il file di avvio, lo strumento necessario, se è presente e come installarlo; output a colonne larghe, a blocchi o TAB secondo il terminale.
- `ow run --show-command` stampa su stderr la directory di lavoro e il comando esatto.
- I messaggi di strumento mancante indicano il comando esatto che manca.
- `ow compile` ora stampa il linguaggio scelto e le alternative ignorate quando il progetto contiene più linguaggi.
- `ow info` stampa il linguaggio registrato nel wrapper e lo strumento necessario con stato `found`/`missing`.
- `ow info` stampa anche la cartella del progetto a cui punta il wrapper (`project dir`).
- Il wrapper passa al formato 4: aggiunge `let project_dir` con il percorso relativo alla cartella del wrapper; la lettura dei formati 2 e 3 resta supportata.

- Aggiunti quattro linguaggi: TypeScript (compilazione con `tsc`, esecuzione con `node`), Perl, Dart ed è Kotlin (compilazione con `kotlinc`/`java -jar` o esecuzione con `kotlin`). Ordine dei linguaggi aggiornato: Python, JavaScript, TypeScript, Ruby, Perl, PHP, Java, Kotlin, C#, Dart, Go, C, C++, Rust, Lua, Shell.

- Aggiunti tre linguaggi: Swift (esecuzione interpretata con `swift <file>`, ignora `Package.swift`), R (esecuzione con `Rscript --vanilla`) ed Elixir (esecuzione con `elixir`, i file `.ex` compilati non sono supportati). Ordine dei linguaggi aggiornato: Python, JavaScript, TypeScript, Ruby, Perl, PHP, Java, Kotlin, C#, Swift, Dart, Go, C, C++, Rust, Lua, R, Elixir, Shell.

- `ow compile` registra linguaggio e file di avvio del progetto; il wrapper passa al formato 3, che aggiunge al formato 2 il blocco con linguaggio e file di avvio. Per i progetti Python sceglie `main.py`, poi `__main__.py`, poi l'unico `.py`; per JavaScript sceglie `main.js`, poi `index.js`, poi `app.js`, poi l'unico `.js`; per Ruby sceglie `main.rb`, poi `app.rb`, poi l'unico `.rb`; per PHP sceglie `main.php`, poi `index.php`, poi l'unico `.php`; per Java sceglie `Main.java` con `public static void main`, poi l'unico `.java` con `main`; per C# richiede un file `.csproj`; per Lua sceglie `main.lua`, poi `init.lua`, poi l'unico `.lua`; per Shell sceglie `main.sh`, poi `run.sh`, poi l'unico `.sh`; per Go usa `main.go` con `package main` (`go run .`) oppure l'unico `.go` (`go run <file>`); per C usa `main.c` oppure l'unico `.c`; per C++ usa `main.cpp`, `main.cc` o `main.cxx`, oppure l'unico sorgente C++; per Rust usa `Cargo.toml` (`cargo run --quiet`) oppure l'unico `.rs` (`rustc`). Se non può decidere lo dice e non compila. In un progetto con più linguaggi eseguibili vince, in ordine fisso, Python, JavaScript, TypeScript, Ruby, Perl, PHP, Java, Kotlin, C#, Dart, Go, C, C++, Rust, Lua, Shell, e il wrapper registra la scelta.
- `ow run progetto.ow` esegue il progetto Python, JavaScript, TypeScript, Ruby, Perl, PHP, Java, Kotlin, C#, Dart, Go, C, C++, Rust, Lua o Shell con il suo interprete/toolchain, compilando prima C, C++ e Rust se necessario, nella cartella del progetto, passando gli argomenti dopo `--`, collegando stdin/stdout/stderr e restituendo il codice di uscita del progetto. `ow run --list progetto.ow` mantiene il vecchio elenco. Se l'interprete o il compilatore manca, messaggio chiaro con istruzioni di installazione.

- Interpolazione di stringhe: dentro una stringa, `${...}` vale il valore dell'espressione convertito in testo come `str()`. `$` non seguito da `{` resta `$`; `\${` scrive `${` letterale.

- `try { ... } catch nome { ... }`: esegue il primo blocco e, se si verifica un errore di runtime, esegue il secondo con `nome` legato al messaggio dell'errore (stringa). Gli errori di sintassi non si catturano.
- Valori predefiniti per i parametri di funzione: `fn nome(a, b = 10) { ... }`. Un parametro con predefinito non può precedere uno senza; il predefinito si valuta a ogni chiamata e può usare parametri precedenti e variabili esterne.
- `contains(list, value)` e `index(list, value)`: ricerca in una lista (confronto per uguaglianza di valore, anche liste annidate). I nomi esistevano già per le stringhe; ora funzionano anche sulle liste.
- `read(path)`: legge il contenuto di un file come stringa; errore con percorso e ragione se il file non esiste o non è leggibile.
- `for x in lista { ... }`: il `for` accetta anche una lista; `x` è il valore di ogni elemento, in ordine; su lista vuota il corpo non gira.
- `split(testo, separatore)`: restituisce una lista di stringhe; senza separatore divide sulle spaziature; separatore vuoto è errore.
- `join(lista, separatore)`: unisce una lista in una stringa; gli elementi non stringa usano `str()`.

### Correzioni

- Il wrapper non interpreta più `${` nei nomi dei file e delle cartelle come interpolazione di stringa: il traduttore e `ow compile` scrivono `\${`, quindi un progetto in una cartella `café ${x}` funziona.
- I campi del wrapper con caratteri non ASCII (`let project = "café"`) vengono letti come UTF-8: prima ogni byte diventava un carattere separato e `ow run` non trovava più la cartella del progetto.
- Un errore di compilazione non lascia più il file `.build.lock` nella cache: prima la `ow run` successiva poteva attendere fino a 60 secondi. Il lock viene rilasciato anche quando `cc`, `c++`, `rustc`, `go`, `tsc`, `javac`, `kotlinc` o `dotnet` falliscono.
- La cache di compilazione è per utente (`<temp>/openwork/<utente>/...`). Un errore diverso da "lock già esistente", per esempio una cartella senza permesso di scrittura, ora fa fallire subito `ow run` con un messaggio chiaro invece di attendere per sempre.
- La compilazione di un singolo file Rust prende il lock di build: due `ow run` insieme non scrivono più lo stesso binario.
- `for i in 0..N` con N più grande del limite di esecuzione dà un errore (`range is too large`) invece di allocare una lista enorme e finire la memoria.
- Swift: `Package.swift` è ignorato nella scansione, come documentato nel README. Un progetto con solo `Package.swift` dice chiaramente che non ci sono sorgenti supportati.
- Java: la classe con `public static void main` viene scelta anche quando il file dichiara prima una classe di supporto.
- Il modello R e il suo test non stampano più una riga vuota in fondo: `cat(..., sep = "\n")` scrive già il ritorno a capo dopo l'ultima riga.
- Il test Swift del codice di uscita importa `Foundation`, quindi `exit(7)` funziona anche su Linux.
- I test R normalizzano le fine riga: su Windows R scrive `\r\n`, quindi la suite resta verde anche lì.
- Il job CI `swift` usa `ubuntu-24.04` (la release per cui è costruito il pacchetto Swift) e installa `libncurses6` solo se manca.
- Il test `compiles_with_force_flag_alone` non usa più `certificate.json` nella cartella temporanea condivisa: non cancella più file di altri processi e non fallisce quando un altro test lascia un certificato lì.

### Test e copertura

- CI: su Ubuntu vengono stampate le versioni di Python, Node.js, Ruby, PHP, JDK, Go, C, C++, Rust e Bash prima dei test.
- CI: un passo fallisce se un test di linguaggio viene saltato su Ubuntu.
- CI: uno smoke test esegue un progetto vero per ognuno dei dieci linguaggi supportati (Python, JavaScript, Ruby, PHP, Java, Go, C, C++, Rust, Shell) e confronta output ed exit code.
- Test di integrazione automatici per Perl, TypeScript, Dart e Kotlin in `runner/tests/new_languages.rs`: 31 test (7 per Perl, 8 per TypeScript, 7 per Dart, 9 per Kotlin) che coprono caso normale, argomenti, codice di uscita non zero, stdin, avvio in sottocartella, strumento mancante con PATH finto, avvio ambiguo, errore di compilazione (TypeScript e Kotlin) e due file `.kt` che si usano a vicenda. Saltano solo se lo strumento non è disponibile.
- Test di integrazione automatici per Swift, R ed Elixir in `runner/tests/new_languages.rs`: 22 test (7 per Swift, 7 per R, 8 per Elixir) che coprono caso normale, argomenti, codice di uscita non zero, stdin, avvio in sottocartella, strumento mancante con PATH finto, avvio ambiguo, e per Elixir il caso con solo `.ex` (errore chiaro). Saltano solo se lo strumento non è disponibile.
- CI: lavoro indipendente `sdks` scarica e mette in cache gli SDK di Dart (3.14.3) e Kotlin (2.0.21) con `actions/cache`, poi esegue i progetti veri creati con `ow new --lang dart` e `ow new --lang kotlin` confrontando l'output.

### Correzioni

- Go: `ow run` compila con `go build` in una cache e poi esegue il binario; il codice di uscita arriva senza la riga `exit status N` su stderr, e la ricompilazione avviene solo se un sorgente o `go.mod` è più nuovo.
- Rust/Cargo: `ow run` controlla le date prima di chiamare `cargo build`, quindi non stampa `building Rust project...` quando non ricompila.
- `ow compile`: quando `-o` punta a una cartella con un `certificate.json` di un'altra app, si ferma con un messaggio che nomina il file in conflitto e suggerisce `--force` o un'altra cartella; con `--force` sovrascrive e lo dice.
- Documentata in README la directory di lavoro: i progetti eseguibili usano la cartella del progetto, mentre un `.ow` eseguito con `ow run file.ow` usa la cartella corrente.
- Un wrapper `.ow` può essere spostato insieme alla sua cartella di progetto: `ow run` trova la cartella anche se è stata rinominata, usa il file di avvio come indizio e ricompila la cache quando cambia il percorso reale del progetto. Se la cartella viene cancellata, `ow run` stampa `project directory not found` e chiede di ricompilare. I wrapper vecchi con percorsi assoluti continuano a funzionare se la cartella esiste.

### Modifiche di comportamento

- `input(prompt)`: il prompt viene scritto su stderr invece che su stdout.

### Bug corretti

- Crash per ricorsione: le chiamate di funzione nidificate si fermano con errore dopo 384 chiamate, per non traboccare lo stack nativo.
- `-0` non viene più stampato come `-0`.
- Messaggi di errore di `gcd`, `lcm`, `sqrt`, `pow` e `clamp` corretti (argomenti non validi, divisione per zero, dominio).
- `ow compile ... --force` non sovrascrive più il certificato di un'altra app nella stessa cartella.
- `ow fmt file -w` scrive il file formattato al posto giusto.
- `--help` dei sottocomandi (`run`, `check`, `verify`, `info`, `new`, `compile`, `fmt`) mostra l'uso.
- Argomenti non UTF-8 gestiti senza panic.
- Pipe chiusa (broken pipe) gestita senza panic.
- Overflow di `sub` gestito con errore invece di panic.
- `repeat` con conteggio enorme rifiutato sopra 10 MB.
- `ow-translate --help` e `-h` stampano l'uso ed escono con codice 0; le opzioni sconosciute danno `invalid option` invece di `stat <opzione>`.

### Test e copertura

- Test del runner Rust per errori e casi limite (aritmetica, funzioni, liste, input, `open`, certificate).
- Test end-to-end in `scripts/test-cli.sh` con controllo di codice di uscita e testo.
- Copertura Go del traduttore portata da 89,1% a 98,9% statements.
- Test di integrazione per il binario `ow-translate` (nessun argomento, `--help`, `-h`, `--version`, opzione sconosciuta, directory mancante, progetto vuoto, progetto valido).
- Test FFI che chiama il traduttore vero su un piccolo progetto.
- Confronto tra `ow --version` e `ow-translate --version` in CI.

### CI

- Passo di installazione reale su Ubuntu e macOS: esegue lo script di setup in una cartella temporanea, poi chiama il binario installato con `--version` e `check` su un esempio.
- Passo CI che confronta le versioni di `ow` e `ow-translate`.
- Test Go e Rust eseguiti in CI su Linux, macOS e Windows.

### Prestazioni

- (nessuna misurazione di prestazioni in questo ciclo)

### Documentazione

- README aggiornato con la riga di comando di `ow-translate`, i flag e i limiti (ricorsione 384 chiamate, numeri in doppia precisione, `%` col segno del primo numero).
- Versione unica letta da `go/cmd/ow-translate/VERSION`; `ow` e `ow-translate` stampano la stessa versione.
- `setup.sh` e `setup.ps1` verificano il risultato del comando `run`.
