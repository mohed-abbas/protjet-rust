# D-019 — Le pont réseau : qui répond `ERROR` quand un rappel échoue

| Champ    | Valeur                          |
|----------|---------------------------------|
| Id       | D-019                           |
| Date     | 2026-12-29                      |
| Auteurs  | murx                            |
| Statut   | proposée                        |
| Commits  | 412da9d, 720cdfd                |

## 1. Contexte

D-003 a choisi un trait `Host` : le serveur distant l'implémente en envoyant une trame `SENSE`, `ACT` ou `RAND`, puis
en attendant `SENSED`, `ACTED` ou `DREW` (K.6). C'est `RemoteHost`, dans `crates/exec/src/remote_host.rs`.

Un rappel peut échouer de plusieurs façons, et K.8 ne les traite pas toutes pareil :

| Ce qui arrive | Ce que le serveur doit faire |
|---|---|
| Une trame valide, mais pas la réplique attendue (K.4) | `ERROR unexpected_message`, puis fermer |
| Type inconnu, `len` trop grand, JSON invalide, `SENSED` avec `BadHeader` (K.2, K.3) | `ERROR bad_frame`, puis fermer |
| Connexion fermée ou coupée, client qui se tait | fermer, sans `ERROR` |

Dans tous les cas il n'y a pas de `RESULT` (K.6). La question : qui envoie cet `ERROR` et ferme la connexion, le pont
ou le serveur ?

## 2. Options envisagées

### Option A — Le pont renvoie l'erreur, le serveur répond

`RemoteHost` renvoie un `HostError`. `HostError::error_code()` donne le code à envoyer, ou `None` pour fermer sans rien
dire. `run_turn` s'arrête et rend l'erreur telle quelle.

- Un seul endroit envoie `ERROR` et ferme : la machine d'états du serveur, qui le fait déjà pour `OPEN`, `SUBMIT` et
  `EXEC`.
- Le serveur doit penser à appeler `error_code()`.

### Option B — Le pont envoie `ERROR` lui-même

- Le serveur n'a plus qu'à fermer.
- Deux endroits envoient `ERROR`. Si le serveur répond aussi à l'erreur reçue, le client en reçoit deux.

### Option C — Traduire l'échec en faute du programme

- `run_turn` rendrait toujours un résultat.
- Contraire à K.6 : une exécution dont un rappel échoue ne produit pas de `RESULT`. Aucune faute de B.5 ne correspond.

## 3. Ce que l'assistant IA a proposé

L'assistant (Claude) a proposé l'option A et l'a écrite :

- `RemoteHost` emprunte un lecteur et un écrivain (`Read`, `Write`), pas un `TcpStream` : les tests utilisent des
  tampons en mémoire, et le serveur récupère sa connexion après le tour ;
- le **type** de la réplique est vérifié **avant** son JSON (K.3). Un mauvais type avec un JSON invalide donne donc
  `unexpected_message`, et pas `bad_frame` ;
- le pont ne fixe aucun délai. C'est au serveur d'appeler `set_read_timeout` sur la connexion : un client qui se tait
  donne alors une erreur de lecture, donc une fermeture sans `ERROR` ;
- chaque rappel alloue (le JSON et la trame). La règle « aucune allocation dans la boucle » porte sur le moteur, qui
  n'alloue toujours pas (D-008) ; ici, chaque rappel attend déjà un aller-retour réseau.

Vérifié : 9 tests, dont les 12 mauvais types possibles pour chacun des 3 rappels, une coupure à chaque octet d'une
réplique, et un tour complet sur TCP. Les 68 exécutions du corpus, rejouées par un vrai TCP avec un client qui lit les
octets sans passer par `exec`, donnent les rappels et le `RESULT` attendus. Ce client est un script local, il n'est pas
dans le dépôt.

Mesuré sur la même machine : 100 `RAND` prennent 4 088 ms avec `write_frame` tel qu'il est dans `main`, et 1,5 ms avec
la correction de la PR #6 (D-009).

### Mise à jour du 2027-01-02 : le pont est branché dans le serveur

Jusqu'ici, le serveur fermait la connexion au premier rappel (D-013). L'assistant a branché `RemoteHost` dans
`crates/exec/src/server.rs`. Ses choix :

- le trait `Link` a une méthode `host()`, qui donne l'hôte d'une exécution sur ce transport. Un autre transport (la forme
  texte `--in`/`--out`, facultative) fournira le sien sans changer la machine d'états ;
- `HostError` se convertit en `Stop` à un seul endroit, avec `error_code()`. Le `?` de Rust fait la conversion : on ne
  peut plus oublier le code, la crainte de la section 5 ;
- un client muet pendant **5 minutes** est considéré comme parti, et sa connexion est fermée sans `ERROR` (K.8). La spec
  ne donne pas de durée. Trop court, le délai couperait une personne qui répond à la main ; sans délai, un client
  débranché garderait son fil pour toujours. Il vaut pour toute la connexion, donc aussi entre deux `EXEC` ;
- le serveur utilise `thread::Builder::spawn`, qui renvoie une erreur si le système refuse un fil. `thread::spawn`
  paniquerait (invariant 5).

Vérifié : `demo-exec.py --mode tcp` donne 65 cas conformes sur 65 (56 avant), et la CI le lance maintenant. Mauvaise
réplique, JSON invalide, trame trop longue, coupure et 200 clients partis pendant un rappel : le serveur répond comme
K.8 le dit et continue. Trois erreurs mises exprès dans le branchement sont trouvées par les tests.

## 4. Ce que nous avons décidé, et pourquoi

> *Brouillon proposé par l'assistant — à relire et reformuler par l'équipe avant de passer en « adoptée ».*

Option A. L'envoi de `ERROR` et la fermeture restent au même endroit pour toute la connexion, et le pont ne fait qu'une
chose : poser une question et lire sa réponse.

## 5. Ce qui nous ferait changer d'avis

> *Brouillon — à compléter par l'équipe.*

- Si le serveur oublie d'appeler `error_code()` à un endroit : il faudrait rendre l'oubli impossible, par exemple avec
  un type de retour qui oblige à traiter le code.
- Si l'allocation par rappel se voit dans une mesure de débit : on réutiliserait un tampon d'un rappel à l'autre.
