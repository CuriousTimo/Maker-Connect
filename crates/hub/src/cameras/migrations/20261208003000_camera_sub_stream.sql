-- A network camera's sub stream (#136): a second address, read for small views; empty: the main one.
ALTER TABLE cameras ADD COLUMN sub_url text;
