# Anamnesis & The World of *Loci* — Project Governance (`GOVERNANCE.md`)

> *"The tools belong to the public; what humans create and learn with them holds the value."*

This governance constitution exists so **Anamnesis** and **The World of *Loci*** stay faithful to their founding values over decades—outliving any single maintainer, platform, or company.

---

## Article 1 — The Immutable Core Charter

No maintainer, council vote, or contributor may violate these six core protections without following the Supermajority Amendment rule below:

1. **Permanent Copyleft Code (`AGPL-3.0-or-later`):** All core Anamnesis software—clients, sync engines, and server deployments—remains licensed under the **GNU Affero General Public License v3.0 or later** ([`LICENSE`](./LICENSE)). Hosted instances may never privatize modifications.
2. **Canonical Commons (`CC-BY-SA-4.0`) & 100% Creator Ownership:** Canonical lore, world art, and project documentation remain under **`CC-BY-SA-4.0`** ([`world/loci/LICENSE.md`](./world/loci/LICENSE.md)). Independent courses, flashcard decks, avatars, and worlds built *for* Anamnesis remain 100% owned by their creators and may be shared freely or sold under any terms.
3. **Human-First Ethos (Strict AI Boundary):** Zero AI-generated art, 3D models, textures, music, sound effects, lore, or course content may enter official repositories or canonical *Loci* packs.
4. **Universal Open Taxonomy (UDC):** Subject organization uses the open **Universal Decimal Classification (UDC)**—never proprietary or trademarked classifications.
5. **Zero-CLI & Zero-Bloat On-Demand Philosophy:** Everyday learners never touch terminals, VPN setup, or exposed crypto hashes; external creative tools install strictly on demand.
6. **Zero Corporate Enclosure:** Official namespaces, release signing keys, and community infrastructure may never be sold to or enclosed by a for-profit corporate gatekeeper.

**Core Charter Amendments:** Amending Article 1 requires at least a **30-day public RFC** and **75%+ approval across every domain** (Creative, Education, and Engineering stewards).

---

## Article 2 — Phase 1: Founder Stewardship (Current Phase)

During early architecture and community formation:

* **Founder Steward:** **Elaina (`ElainaJourney`)** holds final stewardship, editorial direction, and release authority over Anamnesis and canonical *The World of Loci*.
* **Accountability & Transparency:** All major architectural, lore, and roadmap decisions are recorded openly in the repository (`VISION.md`, `SPEC.md`, `world/loci/`) and public issues/discussions, bound strictly by the **Immutable Core Charter**.
* **Equal Recognition Mandate:** Non-code creative contributions (3D art, textures, music, SFX, lore, courses, translations, testing) carry **equal standing** with engineering commits in [`CONTRIBUTORS.md`](./CONTRIBUTORS.md), Git commit history (`Co-authored-by:`), and the in-world *Hall of Cartographers*.

---

## Article 3 — Phase 2: The Balanced Stewardship Council (Growth Phase)

When the active contributor community matures—or upon voluntary transition or activation of Article 4—day-to-day governance transitions from solo Founder Stewardship to a **6-Seat Balanced Stewardship Council**:

* **2 Creative Stewards** (representing 3D artists, illustrators, musicians, sound designers, and *Loci* lorebuilders)
* **2 Education Stewards** (representing course authors, teachers, deck makers, and active learners)
* **2 Engineering Stewards** (representing Rust/desktop, extension, networking, and Godot maintainers)

**Why Equal Seats Matter:** Engineering stewards can never outvote Creative or Education stewards on world ethos, UX simplicity, or accessibility decisions.

* **Council Terms & Decisions:** Stewards serve staggered 2-year terms (renewable) selected transparently by contributors active across each domain over the preceding 12 months. Routine decisions pass by lazy consensus (72-hour public comment window with zero blocking objections); contested decisions require a simple majority across the Council with at least one vote in favor from each of the three domains for cross-cutting changes.

---

## Article 4 — Continuity & Post-Founder Succession Protocol

A healthy open project must never stall or fragment if its founder steps back or becomes unreachable:

1. **Voluntary Handover:** The Founder Steward may designate trusted interim co-stewards or initiate the Phase 2 Balanced Stewardship Council at any time via a signed public announcement in the repository.
2. **Unreachable Founder Continuity Trigger:** If the Founder Steward has no recorded project activity and does not respond to public maintainer outreach for **120 consecutive days** (with documented public check-ins logged at **day 60** and **day 90**), stewardship authority automatically vests in:
   * The seated **Balanced Stewardship Council** (if already active), or
   * An **Emergency Transition Troika** comprising the most active trusted contributors from at least two domains (specifically including both Creative/Lore and Engineering) to seat the first 6-person Stewardship Council within 60 days.
3. **Neutral Infrastructure & Fiscal Home:** As community funding or shared hosting grows, trademarks, primary domain registrations, and release signing authority are intended to be held by a recognized **nonprofit open-source fiscal host** (such as Software Freedom Conservancy or an Open Collective 501(c)(3)/equivalent fiscal host)—never an individual's personal proprietary company.
4. **Fork Right & Public Archive Guarantee:** Because code (`AGPL-3.0-or-later`) and canonical world assets (`CC-BY-SA-4.0`) remain 100% open in version control, the community always retains an unambiguous right to mirror and continue the project under Article 1 guarantees.

---

## Article 5 — Day-to-Day Decisions & Conduct

* **Small Fixes & Polish:** Reviewed and merged by any module maintainer with verifying tests passing.
* **New *Loci* Lore & Biome Assets:** Submitted via [`CONTRIBUTING.md`](./CONTRIBUTING.md), verified as `ai_generated: false` under `CC-BY-SA-4.0` (or `CC0`), aligned with [`world/loci/STYLE_GUIDE.md`](./world/loci/STYLE_GUIDE.md), and merged with full contributor attribution.
* **Breaking Spec or Governance Proposals:** Open a brief RFC issue or discussion thread and allow at least 7 days for public feedback.
* **Community Conduct:** Be kind, welcoming to newcomers of every technical background, respectful of creators and learners of all abilities, and zero-tolerance toward harassment, discrimination, or deceptive attribution.
