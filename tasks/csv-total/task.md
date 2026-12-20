`./data/sales.csv` has a header line `item,qty,price` followed by one row per sale, for example `apple,3,25`.
`qty` and `price` are whole numbers (price in cents).

A row is bad if it does not have exactly three fields or if qty or price is not a whole number.
First, while reading, print `bad row: <the row>` for each bad row and skip it.
Then print one line per item with its total revenue (qty times price, summed over its rows), in the order the items first appear, formatted `<item>: <revenue>`.
Finally print `total: <sum of all revenue>`.
