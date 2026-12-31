package accounts

import "context"

type Memory map[string]Account

func (m Memory) FindByID(ctx context.Context, id string) (*Account, error) {
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	account, ok := m[id]
	if !ok {
		return nil, ErrNotFound
	}
	return &account, nil
}
