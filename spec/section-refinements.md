Section refinements
===================

The server stores nullable listing decisions. Client inspection, workload totals and time checks resolve them against current course values. See [input](input.md) and [API](api.md). The planner compares Argos against the patched catalog before emitting listing fields. The client and planner read the same [time slot rules](time-slots.md) in `data/bell.json`. The historical `data/lab-formats.json` has no active consumer.

See the [Fall 2027 review](../data/fall2027-review.md) for seed findings and open decisions.
