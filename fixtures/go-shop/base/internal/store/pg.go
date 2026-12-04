package store

type Pg struct{}

func NewPg() *Pg {
	return &Pg{}
}

func (p *Pg) Save(id string) error {
	return nil
}

func (p *Pg) Find(id string) string {
	return id
}
