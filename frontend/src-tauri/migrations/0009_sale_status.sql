UPDATE sales
SET status = CASE
    WHEN remaining_cents - COALESCE((SELECT SUM(debt_reduced_cents) FROM sale_returns WHERE sale_id = sales.id), 0) = 0 THEN 'paid'
    WHEN amount_paid_cents = 0 THEN 'debt'
    ELSE 'partial'
END
WHERE is_cancelled = 0
  AND EXISTS (
      SELECT 1 FROM sale_returns WHERE sale_id = sales.id AND debt_reduced_cents > 0
  );
