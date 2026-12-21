/** Extensions that claim the same sites, matched as the core matches a link
 * to a source (see `matches_url`): a domain covers itself and its subdomains. */

export interface DomainClaim {
  id: string;
  name: string;
  domains: string[];
  enabled: boolean;
}

/** Whether a link on one of these domains could be on the other. */
export function domainsOverlap(a: string, b: string): boolean {
  const x = a.trim().toLowerCase();
  const y = b.trim().toLowerCase();
  return x !== "" && y !== "" && (x === y || x.endsWith(`.${y}`) || y.endsWith(`.${x}`));
}

export interface SharedDomains {
  /** Other extensions claiming some of the same sites, with those sites. */
  others: { name: string; domains: string[] }[];
  /** Which one a pasted link on a shared site opens with: the first enabled
   * one by name, as the core picks when it does not know where a link came
   * from. Null when none of them is enabled. */
  pastedOpensWith: string | null;
}

/** How `self` (installed or about to be) shares sites with `installed`. */
export function sharedDomains(self: DomainClaim, installed: DomainClaim[]): SharedDomains | null {
  const others = installed
    .filter((o) => o.id !== self.id)
    .map((o) => ({
      claim: o,
      domains: o.domains.filter((d) => self.domains.some((s) => domainsOverlap(s, d))),
    }))
    .filter((o) => o.domains.length > 0);
  if (others.length === 0) return null;
  const first = [self, ...others.map((o) => o.claim)]
    .filter((c) => c.enabled)
    .sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0))[0];
  return {
    others: others.map((o) => ({ name: o.claim.name, domains: o.domains })),
    pastedOpensWith: first?.name ?? null,
  };
}
