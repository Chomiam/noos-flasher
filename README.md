<p align="center">
  <img src="assets/branding/noos-logo.svg" alt="Noos" width="340">
</p>

<h1 align="center">Noos Flasher</h1>

<p align="center">
  <strong>La façon la plus simple de créer une clé USB bootable pour Linux ou Windows 10/11.</strong>
</p>

<p align="center">
  Une application native Rust propulsée par <strong>Iced</strong> et <strong>libcosmic</strong> — rapide, épurée et sécurisée, sans ligne de commande.
</p>

<p align="center">
  <a href="https://github.com/Chomiam/noos-flasher/releases/latest">
    <img src="https://img.shields.io/badge/Télécharger-la%20dernière%20version-1c71d8?style=for-the-badge" alt="Télécharger">
  </a>
</p>

---

## Une clé USB prête en 3 étapes

Noos Flasher détecte automatiquement le type d'image que vous sélectionnez (ou glissez-déposez dans la fenêtre), règle les options adaptées et vous guide sans surcharge visuelle jusqu'à la création de la clé.

Que vous prépariez une distribution Linux, une image disque `.img` ou un installateur Windows 10/11 UEFI, l'interface reste claire, réactive et s'intègre nativement à votre bureau grâce à **libcosmic** (rendu GPU/CPU via Iced).

## Pourquoi Noos Flasher ?

- **Interface native Iced / libcosmic** — 100 % Rust, rendu fluide et léger, thèmes clair/sombre automatiques, sans WebView ni dépendance GTK.
- **Interface épurée et progressive** — les options de partitionnement/formatage et le **Debloat Studio** n'apparaissent que lorsqu'une véritable ISO Windows est détectée.
- **Glisser-déposer & détection continue** — glissez une ISO Linux hybride, une image `.img` ou une ISO Windows UEFI directement dans la fenêtre ; les clés USB branchées/débranchées sont détectées automatiquement en temps réel.
- **Vérification automatique des mises à jour** — détecte les nouvelles versions sur GitHub au démarrage (et à la demande dans *À propos*) avec lien de téléchargement direct vers l'AppImage ou le `.exe`.
- **Windows 11 simplifié** — contournement des vérifications TPM 2.0, Secure Boot, CPU, RAM et stockage, avec compte administrateur local préconfiguré (`BypassNRO`).
- **Debloat Studio intégré** — 22 optimisations classées par catégorie, profils rapides (*Recommandé*, *Tout*, *Minimal*, *Aucun*) et aperçu/copie des scripts `autounattend.xml` et PowerShell générés.
- **Sécurité par conception** — les disques internes, NVMe et partitions système sont exclus automatiquement ; sur Linux l'écriture est isolée dans un worker privilégié via Polkit (`pkexec`), sur Windows l'exécutable embarque un manifeste UAC (`requireAdministrator`).
- **Suivi clair en temps réel** — barre de progression fixe en bas de fenêtre (étape, pourcentage, débit en Mo/s, octets traités), notifications toast et tiroir contextuel pour le journal détaillé.
- **NTFS & gros `install.wim` pris en charge** — formatage FAT32/NTFS et découpage automatique des fichiers `install.wim` > 4 Gio en `.swm` (`wimlib-imagex` embarqué sur Linux, `dism.exe` natif sur Windows).

## Fonctionnalités

### Création de clés USB Linux

- Écriture directe par blocs (mode DD) des ISO hybrides et images `.img`.
- Détection automatique des signatures MBR, GPT, ISO 9660, El Torito et UDF.
- Synchronisation matérielle (`fsync`) et mesure du débit en temps réel.

### Création de clés USB Windows 10/11 UEFI

- Partitionnement **GPT** ou **MBR** et formatage **FAT32** ou **NTFS**.
- Découpage automatique de `install.wim` en volumes `.swm` lorsque FAT32 est utilisé.
- Injection d'un fichier `autounattend.xml` autonome et de scripts PowerShell (`noos_debloat.ps1`, `noos_firstlogon.ps1`).
- Compte administrateur local, connexion automatique, clavier/langue `fr-FR` et contournement de l'OOBE.
- **Debloat Studio** : suppression de Copilot, Recall, Bing, Cortana, Widgets, OneDrive et bloatwares, réduction de la télémétrie, menu contextuel classique et optimisations système.

### Sécurité et fiabilité

- Exclusion stricte des disques internes, NVMe non-USB, partitions système (`/`, `/boot`, `/home`, `[SWAP]`, etc.) et médias en lecture seule.
- Double validation de la cible : côté interface et côté worker privilégié.
- Élévation de privilèges via `pkexec` : l'interface graphique ne s'exécute jamais en `root`.
- Modale de confirmation récapitulative avant toute opération destructive et possibilité d'annuler en cours de route.

## Téléchargement

Choisissez le format adapté à votre système depuis la page des releases :

| Système | Format |
| --- | --- |
| Linux (x86_64) | [AppImage universelle](https://github.com/Chomiam/noos-flasher/releases/latest) |
| Windows 10 / 11 (x86_64) | [Exécutable portable `.exe`](https://github.com/Chomiam/noos-flasher/releases/latest) |

> **Windows** : `noos-flasher-x86_64-windows.exe` est un exécutable portable autonome (aucune dépendance externe : montage ISO, formatage et découpage `dism.exe` sont natifs). Une demande d'élévation UAC est affichée au lancement pour autoriser l'accès direct aux clés USB.

> **Arch Linux (AUR)** : également installable via `yay -S noos-flasher`.

<p align="center">
  <a href="https://github.com/Chomiam/noos-flasher/releases/latest">
    <strong>Ouvrir la page des téléchargements →</strong>
  </a>
</p>

## Compiler depuis les sources

### Linux

Prérequis : Rust `1.93+`, `pkg-config`, `libxkbcommon-dev`, `libfontconfig1-dev`, `libwayland-dev` et les outils runtime (`parted`, `dosfstools`, `ntfs-3g`, `polkit`, `util-linux`).

```bash
git clone https://github.com/Chomiam/noos-flasher.git
cd noos-flasher
cargo build --release
# Ou pour générer directement l'AppImage :
./packaging/build-appimage.sh
```

### Windows

Prérequis : Rust `1.93+` (toolchain MSVC) et Visual Studio Build Tools.

```powershell
git clone https://github.com/Chomiam/noos-flasher.git
cd noos-flasher
cargo build --release
# Binaire généré : target\release\noos-flasher.exe
```

## Contribuer

Les rapports de bugs, suggestions et contributions sont les bienvenus sur [GitHub](https://github.com/Chomiam/noos-flasher/issues).

## Licence

Noos Flasher est distribué sous licence **MIT**. Voir [LICENSE](LICENSE).
