# PUG presets and Discord sync

Implement the accepted decisions in [PLAN.md](PLAN.md) across Deadlock-Turniere and Deadlock-Bots. The website owns tournament setup and state. Discord mirrors that state and submits the same player and organizer actions through the internal API.

The changes build on the signup guards in Turniere PR #36 and the central migration in Deadlock-Bots PR #482. Production rollout follows those prerequisites and the maintainers' merge process. Existing tournaments retain their team formation behavior. New tournaments default to Auto. Keep overflow on the waitlist and use the existing lobby and hero draft flows.

Acceptance: In an isolated environment, create a quick PUG from a preset and approve a member request using the tournament admin roles. Sign up and check in across the website and Discord, then verify both surfaces converge on the same roster. Verify Auto and captain pick produce two full teams, keep overflow on the waitlist, and create one match without a bracket. Verify a captain can pick on either surface and a timed-out turn selects the available player who leaves the smallest rank-sum gap.
